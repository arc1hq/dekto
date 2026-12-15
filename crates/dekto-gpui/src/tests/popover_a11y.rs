//! Popover publication through the production surface: implicit roles, placed bounds,
//! background omission and snapshot invalidation (MENU-S7).
use super::support::published;
use super::{fixtures::*, *};
use crate::retained::a11y::{AccessibilityAction, ActionTarget, SharedSnapshot};
use dekto_core::{
    Accessibility, AccessibilityRole, AccessibilityState, AccessibilityText, Checked, Finite,
    Layer, LayerAnimation, ModalLayer, NodeId, PopoverAlign, PopoverAnchor, PopoverInitialFocus,
    PopoverLayer, PopoverNavigation, PopoverSide,
};
use gpui::accesskit::{self, Action, Role};
use std::time::Duration;

// Creation order: core requires every new ID to exceed the last one.
const DIALOG: u64 = 65_536;
const TRIGGER: u64 = 65_537;
const MENU: u64 = 65_538;
const ITEM: u64 = 65_539;
const CHECKBOX: u64 = 65_540;
const RADIO: u64 = 65_541;

fn declaration(navigation: PopoverNavigation, anchor: NodeId) -> PopoverLayer {
    PopoverLayer {
        anchor: PopoverAnchor::Node(anchor),
        side: PopoverSide::Bottom,
        align: PopoverAlign::Start,
        offset: NonNegative::ZERO,
        match_width: false,
        navigation,
        initial_focus: PopoverInitialFocus::First,
    }
}

fn popover(
    navigation: PopoverNavigation,
    anchor: u64,
    accessibility: Option<Accessibility>,
) -> Props {
    Props {
        view: Layer::Popover(declaration(navigation, id(anchor))).into(),
        style: sized(100.0, 80.0).into(),
        accessibility: accessibility.map(Box::new),
        ..Props::default()
    }
}

fn labelled(label: &str) -> Result<Accessibility, Box<dyn Error>> {
    Ok(Accessibility {
        label: AccessibilityText::new(label.into())?,
        ..Accessibility::default()
    })
}

fn item(
    role: AccessibilityRole,
    label: &str,
    state: AccessibilityState,
) -> Result<Props, Box<dyn Error>> {
    Ok(Props {
        focusable: true.into(),
        press: true,
        style: sized(100.0, 20.0).into(),
        accessibility: Some(Box::new(Accessibility {
            role: Some(role),
            state,
            ..labelled(label)?
        })),
        ..Props::default()
    })
}

fn control(margin: [f64; 4]) -> Result<Props, Box<dyn Error>> {
    let [top, right, bottom, left] = margin;
    Ok(Props {
        focusable: true.into(),
        press: true,
        style: Style {
            margin: Some(super::support::margins([
                Finite::new(top)?,
                Finite::new(right)?,
                Finite::new(bottom)?,
                Finite::new(left)?,
            ])),
            ..sized(40.0, 30.0)
        }
        .into(),
        ..Props::default()
    })
}

fn modal(animation: LayerAnimation) -> Props {
    Props {
        view: Layer::Modal(ModalLayer {
            animation,
            open: true,
        })
        .into(),
        ..Props::default()
    }
}

/// A trigger at the top-left and a `"menu"` popover anchored to it holding a menu
/// item, a checked menu checkbox and an unchecked, disabled menu radio.
fn menu_ops() -> Result<Vec<Op>, Box<dyn Error>> {
    Ok(vec![
        view(TRIGGER, control([0.0; 4])?),
        append(0, TRIGGER),
        view(
            MENU,
            popover(PopoverNavigation::Menu, TRIGGER, Some(labelled("File")?)),
        ),
        append(0, MENU),
        view(
            ITEM,
            item(
                AccessibilityRole::MenuItem,
                "Open",
                AccessibilityState::default(),
            )?,
        ),
        append(MENU, ITEM),
        view(
            CHECKBOX,
            item(
                AccessibilityRole::MenuItemCheckBox,
                "Word wrap",
                AccessibilityState {
                    checked: Some(Checked::True),
                    ..AccessibilityState::default()
                },
            )?,
        ),
        append(MENU, CHECKBOX),
        view(
            RADIO,
            item(
                AccessibilityRole::MenuItemRadio,
                "Tabs",
                AccessibilityState {
                    checked: Some(Checked::False),
                    disabled: true,
                    ..AccessibilityState::default()
                },
            )?,
        ),
        append(MENU, RADIO),
    ])
}

fn close(node: u64) -> Vec<Op> {
    vec![
        Op::Remove {
            parent: id(0),
            child: id(node),
        },
        Op::Destroy { id: id(node) },
    ]
}

fn viewport(cx: &mut gpui::VisualTestContext) -> Bounds<gpui::Pixels> {
    cx.update(|window, _| Bounds::new(point(px(0.0), px(0.0)), window.viewport_size()))
}

fn consumer(
    cx: &mut gpui::VisualTestContext,
    entity: &gpui::Entity<Surface>,
) -> accesskit_consumer::Tree {
    let viewport = viewport(cx);
    let update = cx.update(|window, cx| {
        let surface = entity.read(cx);
        surface
            .renderer
            .accessibility_update(surface.tree(cx), viewport, window.scale_factor())
    });
    accesskit_consumer::Tree::new(update, true)
}

fn window(cx: &mut gpui::VisualTestContext) -> (f64, f64, f32) {
    cx.update(|window, _| {
        let size = window.viewport_size();
        (
            f64::from(f32::from(size.width)),
            f64::from(f32::from(size.height)),
            window.scale_factor(),
        )
    })
}

/// The physical box paint drew `node` at, as the snapshot publishes boxes.
fn painted_rect(
    cx: &mut gpui::VisualTestContext,
    entity: &gpui::Entity<Surface>,
    node: u64,
    scale: f32,
) -> Result<accesskit::Rect, Box<dyn Error>> {
    let painted = painted(cx, entity, id(node)).ok_or("painted")?;
    let edge = |value: gpui::Pixels| f64::from(f32::from(value) * scale);
    Ok(accesskit::Rect {
        x0: edge(painted.left()),
        y0: edge(painted.top()),
        x1: edge(painted.right()),
        y1: edge(painted.bottom()),
    })
}

#[test]
fn open_menu_publishes_only_itself_with_item_roles_and_checked_then_closing_restores_trigger()
-> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    commit(cx, &entity, menu_ops()?)?;
    let tree = consumer(cx, &entity);
    assert!(
        published(&tree, TRIGGER).is_none(),
        "the trigger is behind its menu"
    );
    let menu = published(&tree, MENU).ok_or("menu")?;
    assert_eq!(menu.role(), Role::Menu);
    assert!(!menu.data().is_modal(), "a menu is not a modal dialog");
    assert_eq!(menu.label().as_deref(), Some("File"));
    for (node, role, toggled, disabled) in [
        (ITEM, Role::MenuItem, None, false),
        (
            CHECKBOX,
            Role::MenuItemCheckBox,
            Some(accesskit::Toggled::True),
            false,
        ),
        (
            RADIO,
            Role::MenuItemRadio,
            Some(accesskit::Toggled::False),
            true,
        ),
    ] {
        let published = published(&tree, node).ok_or("menu item")?;
        assert_eq!(published.role(), role);
        assert_eq!(published.toggled(), toggled);
        assert_eq!(published.is_disabled(), disabled);
        assert_eq!(
            published.parent().map(|parent| parent.locate().0.0),
            Some(MENU)
        );
    }
    commit(cx, &entity, close(MENU))?;
    let tree = consumer(cx, &entity);
    assert!(published(&tree, MENU).is_none());
    assert!(published(&tree, ITEM).is_none());
    assert_eq!(
        published(&tree, TRIGGER).ok_or("trigger is back")?.role(),
        Role::Button
    );
    Ok(())
}

#[test]
fn declared_role_wins_and_a_tab_popover_is_a_non_modal_dialog() -> TestResult {
    for (navigation, declared, expected) in [
        (PopoverNavigation::Tab, None, Role::Dialog),
        // A passive popover is an ordinary View: labelled, it is a Group (CB-5).
        (PopoverNavigation::None, None, Role::Group),
        (
            PopoverNavigation::Menu,
            Some(AccessibilityRole::List),
            Role::List,
        ),
        (
            PopoverNavigation::Tab,
            Some(AccessibilityRole::Menu),
            Role::Menu,
        ),
    ] {
        let mut app = TestAppContext::single();
        let (entity, cx) =
            app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
        let accessibility = Accessibility {
            role: declared,
            ..labelled("Options")?
        };
        commit(
            cx,
            &entity,
            vec![
                view(TRIGGER, control([0.0; 4])?),
                append(0, TRIGGER),
                view(MENU, popover(navigation, TRIGGER, Some(accessibility))),
                append(0, MENU),
            ],
        )?;
        let tree = consumer(cx, &entity);
        let layer = published(&tree, MENU).ok_or("popover")?;
        assert_eq!(layer.role(), expected);
        assert!(!layer.data().is_modal());
        assert_eq!(layer.label().as_deref(), Some("Options"));
        assert_eq!(
            published(&tree, TRIGGER).is_some(),
            navigation == PopoverNavigation::None
        );
    }
    Ok(())
}

#[test]
fn bounds_equal_the_placed_box_after_a_flip_and_after_a_snap() -> TestResult {
    // Near the bottom edge the menu flips above its anchor; near the right edge it
    // keeps its side and snaps left.
    for flipped in [true, false] {
        let mut app = TestAppContext::single();
        let (entity, cx) =
            app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
        let (width, height, scale) = window(cx);
        let margin = if flipped {
            [height - 40.0, 0.0, 0.0, 10.0]
        } else {
            [10.0, 0.0, 0.0, width - 50.0]
        };
        let mut ops = vec![view(TRIGGER, control(margin)?), append(0, TRIGGER)];
        ops.extend(menu_ops()?.into_iter().skip(2));
        commit(cx, &entity, ops)?;
        let anchor = painted(cx, &entity, id(TRIGGER)).ok_or("anchor")?;
        let menu = painted(cx, &entity, id(MENU)).ok_or("menu")?;
        if flipped {
            assert_eq!(menu.bottom(), anchor.top(), "flipped above the anchor");
        } else {
            assert_eq!(menu.top(), anchor.bottom(), "kept the bottom side");
            assert_eq!(menu.right(), viewport(cx).right(), "snapped left");
        }
        let tree = consumer(cx, &entity);
        for node in [MENU, CHECKBOX] {
            assert_eq!(
                published(&tree, node).ok_or("placed node")?.data().bounds(),
                Some(painted_rect(cx, &entity, node, scale)?),
                "{node} publishes where paint drew it"
            );
        }
    }
    Ok(())
}

#[test]
fn a_popover_over_a_modal_publishes_only_the_popover() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let mut ops = vec![view(DIALOG, modal(LayerAnimation::None)), append(0, DIALOG)];
    ops.extend(menu_ops()?);
    commit(cx, &entity, ops)?;
    let tree = consumer(cx, &entity);
    assert!(published(&tree, DIALOG).is_none());
    assert!(published(&tree, TRIGGER).is_none());
    assert_eq!(published(&tree, MENU).ok_or("menu")?.role(), Role::Menu);
    assert_eq!(
        tree.state()
            .root()
            .children()
            .map(|node| node.locate().0.0)
            .collect::<Vec<_>>(),
        [1]
    );
    Ok(())
}

#[test]
fn a_menu_opened_from_a_dialog_hides_the_dialog_until_it_closes() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    // The trigger lives in the dialog; the menu paints above the dialog.
    let mut ops = vec![
        view(DIALOG, modal(LayerAnimation::None)),
        append(0, DIALOG),
        view(TRIGGER, control([0.0; 4])?),
        append(DIALOG, TRIGGER),
    ];
    ops.extend(menu_ops()?.into_iter().skip(2));
    commit(cx, &entity, ops)?;
    let tree = consumer(cx, &entity);
    assert!(published(&tree, DIALOG).is_none());
    assert!(published(&tree, TRIGGER).is_none());
    assert!(published(&tree, MENU).is_some());
    commit(cx, &entity, close(MENU))?;
    let tree = consumer(cx, &entity);
    let dialog = published(&tree, DIALOG).ok_or("dialog is back")?;
    assert!(dialog.data().is_modal());
    assert_eq!(
        published(&tree, TRIGGER)
            .and_then(|node| node.parent())
            .map(|parent| parent.locate().0.0),
        Some(DIALOG)
    );
    Ok(())
}

#[test]
fn a_never_painted_anchor_publishes_no_popover_while_it_still_blocks() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let clip = Props {
        style: Style {
            overflow: Some(dekto_core::Overflow::Hidden),
            ..sized(100.0, 100.0)
        }
        .into(),
        ..Props::default()
    };
    commit(
        cx,
        &entity,
        vec![
            view(DIALOG, clip),
            append(0, DIALOG),
            // Clipped out of view on its first frame, so it has never painted.
            view(TRIGGER, control([1000.0, 0.0, 0.0, 1000.0])?),
            append(DIALOG, TRIGGER),
            view(
                MENU,
                popover(PopoverNavigation::Menu, TRIGGER, Some(labelled("File")?)),
            ),
            append(0, MENU),
        ],
    )?;
    assert!(
        painted(cx, &entity, id(MENU)).is_none(),
        "paint draws no menu"
    );
    let tree = consumer(cx, &entity);
    assert!(published(&tree, MENU).is_none());
    assert!(
        published(&tree, TRIGGER).is_none(),
        "the popover still blocks"
    );
    Ok(())
}

fn cache_frame(cx: &mut gpui::VisualTestContext, entity: &gpui::Entity<Surface>) -> u64 {
    let (_, _, scale) = window(cx);
    let viewport = viewport(cx);
    cx.update(|_, cx| {
        entity.update(cx, |surface, cx| {
            let before = surface.renderer.counters().a11y_builds;
            SharedSnapshot::default().build(
                surface.tree(cx),
                &mut surface.renderer,
                viewport,
                scale,
            );
            surface.renderer.counters().a11y_builds - before
        })
    })
}

fn advance(cx: &mut gpui::VisualTestContext, milliseconds: u64) {
    cx.background_executor
        .advance_clock(Duration::from_millis(milliseconds));
    while cx.background_executor.tick() {}
    cx.update(|window, _| window.refresh());
}

#[test]
fn quiet_frames_reuse_the_snapshot_and_a_moved_anchor_rebuilds_it() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    // The anchor rides a sliding dialog: its painted box moves on frames that change
    // neither the tree nor the layout, and the menu follows it.
    let mut ops = vec![
        view(DIALOG, modal(LayerAnimation::Slide)),
        append(0, DIALOG),
        view(TRIGGER, control([0.0; 4])?),
        append(DIALOG, TRIGGER),
    ];
    ops.extend(menu_ops()?.into_iter().skip(2));
    commit(cx, &entity, ops)?;
    assert_eq!(cache_frame(cx, &entity), 1);
    assert_eq!(cache_frame(cx, &entity), 1, "the first quiet frame caches");
    assert_eq!(cache_frame(cx, &entity), 0, "a quiet frame reuses it");
    let before = painted(cx, &entity, id(MENU)).ok_or("menu")?;
    advance(cx, 100);
    let after = painted(cx, &entity, id(MENU)).ok_or("menu")?;
    assert_ne!(
        before.top(),
        after.top(),
        "the menu followed its sliding anchor"
    );
    assert_eq!(cache_frame(cx, &entity), 1, "the placed box moved");
    let (_, _, scale) = window(cx);
    let tree = consumer(cx, &entity);
    assert_eq!(
        published(&tree, MENU).ok_or("menu")?.data().bounds(),
        Some(painted_rect(cx, &entity, MENU, scale)?)
    );
    advance(cx, 1_000);
    cache_frame(cx, &entity);
    cache_frame(cx, &entity);
    advance(cx, 16);
    assert_eq!(
        cache_frame(cx, &entity),
        0,
        "a settled anchor does not rebuild"
    );
    Ok(())
}

#[test]
fn show_context_menu_is_not_advertised_on_a_list_row_without_layout() -> TestResult {
    use dekto_core::{ItemExtent, ListAxis, ListConfig, ListExtent, ListRowsRequest, ListRun};
    const LIST: u64 = 65_600;
    const ROW: u64 = 70_000;
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    commit(
        cx,
        &entity,
        vec![
            view(
                LIST,
                Props {
                    list: Some(Box::new(ListConfig {
                        outline: false,
                        row_metadata: dekto_core::ListMetadata::default(),
                        reorder: false,
                        selection: None,
                        windowed: true,
                        axis: ListAxis::Vertical,
                        extent: ListExtent::Fixed(ItemExtent::new(20.0)?),
                        overscan: None,
                        stick_to_end: false,
                    })),
                    style: Style {
                        shrink: Some(NonNegative::new(0.0)?),
                        ..sized(200.0, 100.0)
                    }
                    .into(),
                    ..Props::default()
                },
            ),
            append(0, LIST),
            view(
                ROW,
                Props {
                    focusable: true.into(),
                    press: true,
                    context_menu: true,
                    ..Props::default()
                },
            ),
            append(LIST, ROW),
            Op::ListRows(Box::new(ListRowsRequest::new(
                id(LIST),
                1,
                1_000_000,
                vec![ListRun { start: 0, count: 1 }].into(),
                vec![dekto_core::ListSplice {
                    at: 0,
                    remove: 0,
                    insert: 1_000_000,
                }]
                .into(),
            )?)),
        ],
    )?;
    let supports = |tree: &accesskit_consumer::Tree| {
        published(tree, ROW).map(|row| row.data().supports_action(Action::ShowContextMenu))
    };
    assert_eq!(
        supports(&consumer(cx, &entity)),
        Some(true),
        "a painted row"
    );
    let weak = entity.downgrade();
    cx.update(|window, cx| {
        crate::application::accessibility_action(
            &weak,
            ActionTarget::Node(id(ROW)),
            AccessibilityAction::Focus,
            window,
            cx,
        );
    });
    cx.simulate_event(gpui::ScrollEvent {
        position: point(px(50.0), px(50.0)),
        delta: gpui::ScrollDelta::Pixels(point(px(0.0), px(-20_000_000.0))),
        ..Default::default()
    });
    assert!(
        painted(cx, &entity, id(ROW)).is_none(),
        "the row left the window"
    );
    assert_eq!(
        supports(&consumer(cx, &entity)),
        Some(false),
        "the focused row is published without layout"
    );
    Ok(())
}

/// The frames the renderer has asked for since the last call, drained.
fn requested(cx: &mut gpui::VisualTestContext) -> usize {
    cx.update(gpui::Window::simulate_next_frame)
}

/// One frame drawn with no change to the tree, the layout or the clock.
fn quiet(cx: &mut gpui::VisualTestContext) {
    cx.update(|window, _| window.refresh());
}

fn published_box(
    cx: &mut gpui::VisualTestContext,
    entity: &gpui::Entity<Surface>,
    node: u64,
) -> Option<Bounds<gpui::Pixels>> {
    cx.update(|_, cx| entity.read(cx).renderer.a11y_published_popover(id(node)))
}

/// Applies `ops` and runs what the next frame's prepaint runs before its paint, with
/// assistive technology on: layout, then the snapshot build. The build places the
/// popover against the anchor's box from the previous paint. Returns the build count.
fn commit_through_prepaint(
    cx: &mut gpui::VisualTestContext,
    entity: &gpui::Entity<Surface>,
    ops: Vec<Op>,
) -> Result<u64, Box<dyn Error>> {
    let viewport = viewport(cx);
    cx.update(|window, cx| {
        let scale = window.scale_factor();
        entity.update(cx, |surface, cx| {
            surface.apply(batch(ops), cx)?;
            Ok(surface.lease(cx, |renderer, core, _| {
                let tree = &mut core.tree;
                renderer.layout(tree, viewport, window);
                let before = renderer.counters().a11y_builds;
                SharedSnapshot::default().build(tree, renderer, viewport, scale);
                renderer.counters().a11y_builds - before
            }))
        })
    })
}

fn move_trigger(margin: [f64; 4]) -> Result<Op, Box<dyn Error>> {
    Ok(Op::Patch {
        id: id(TRIGGER),
        props: dekto_core::PropsPatch {
            style: dekto_core::Patch::Set(control(margin)?.style),
            ..dekto_core::PropsPatch::default()
        },
    })
}

#[test]
fn a_commit_that_moves_the_anchor_publishes_the_painted_box_after_one_requested_frame() -> TestResult
{
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    commit(cx, &entity, menu_ops()?)?;
    requested(cx);
    assert_eq!(cache_frame(cx, &entity), 1);
    assert_eq!(cache_frame(cx, &entity), 1, "the first quiet frame caches");
    quiet(cx);
    assert_eq!(requested(cx), 0, "a quiet frame requests nothing");
    assert_eq!(
        published_box(cx, &entity, MENU),
        painted(cx, &entity, id(MENU))
    );
    assert_eq!(
        commit_through_prepaint(cx, &entity, vec![move_trigger([50.0, 0.0, 0.0, 60.0])?])?,
        1,
        "the commit rebuilds in prepaint"
    );
    // The update's end draws the frame: its paint moves the anchor, then the menu.
    let drawn = painted(cx, &entity, id(MENU)).ok_or("menu")?;
    let behind = published_box(cx, &entity, MENU).ok_or("published menu")?;
    assert_ne!(
        drawn, behind,
        "the build placed against the anchor's old box"
    );
    assert_eq!(
        requested(cx),
        1,
        "paint asks for the frame that publishes it"
    );
    assert_eq!(cache_frame(cx, &entity), 1, "the requested frame rebuilds");
    quiet(cx);
    assert_eq!(published_box(cx, &entity, MENU), Some(drawn));
    let (_, _, scale) = window(cx);
    assert_eq!(
        published(&consumer(cx, &entity), MENU)
            .ok_or("menu")?
            .data()
            .bounds(),
        Some(painted_rect(cx, &entity, MENU, scale)?)
    );
    assert_eq!(requested(cx), 0, "converged: no second extra frame");
    assert_eq!(cache_frame(cx, &entity), 1, "the first quiet frame caches");
    assert_eq!(cache_frame(cx, &entity), 0);
    quiet(cx);
    assert_eq!(requested(cx), 0, "a quiet frame after it requests nothing");
    // With no build pass since the last paint, nothing was published, so a move
    // asks for nothing even though the records are stale.
    commit(cx, &entity, vec![move_trigger([90.0, 0.0, 0.0, 10.0])?])?;
    assert_ne!(
        published_box(cx, &entity, MENU),
        painted(cx, &entity, id(MENU))
    );
    assert_eq!(requested(cx), 0, "no build, no extra frame");
    Ok(())
}

#[test]
fn a_menu_on_a_sliding_dialog_publishes_the_settled_box_after_the_slide() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let mut ops = vec![
        view(DIALOG, modal(LayerAnimation::Slide)),
        append(0, DIALOG),
        view(TRIGGER, control([0.0; 4])?),
        append(DIALOG, TRIGGER),
    ];
    ops.extend(menu_ops()?.into_iter().skip(2));
    commit(cx, &entity, ops)?;
    advance(cx, 100);
    requested(cx);
    // One frame as production draws it with assistive technology on: the build in
    // prepaint, then paint. The clock jumps past the slide's end, so this paint puts
    // the anchor at rest while the build placed the menu against its previous box.
    cache_frame(cx, &entity);
    cx.background_executor
        .advance_clock(Duration::from_millis(1_000));
    quiet(cx);
    let settled = painted(cx, &entity, id(MENU)).ok_or("menu")?;
    assert_ne!(published_box(cx, &entity, MENU), Some(settled));
    // The slide's own trailing frame would also deliver this; the commit test above
    // is the case where only the renderer's accessibility request does.
    assert!(requested(cx) >= 1, "the settling paint asks for a frame");
    assert_eq!(cache_frame(cx, &entity), 1);
    quiet(cx);
    assert_eq!(painted(cx, &entity, id(MENU)), Some(settled), "at rest");
    assert_eq!(published_box(cx, &entity, MENU), Some(settled));
    assert_eq!(
        requested(cx),
        0,
        "converged: nothing moves and nothing asks"
    );
    Ok(())
}

#[test]
fn passive_dismissal_omits_paint_hits_and_accessibility_across_commits() -> TestResult {
    let mut app = TestAppContext::single();
    let events = Rc::new(RefCell::new(Vec::new()));
    let posted = events.clone();
    let (entity, cx) = app.add_active_window_view(|window, cx| {
        surface(
            Rc::new(move |event| posted.borrow_mut().push(event)),
            window,
            cx,
        )
    });
    commit(
        cx,
        &entity,
        vec![
            view(TRIGGER, control([0.0; 4])?),
            append(0, TRIGGER),
            view(
                MENU,
                popover(PopoverNavigation::None, TRIGGER, Some(labelled("Passive")?)),
            ),
            append(0, MENU),
            view(
                ITEM,
                item(
                    AccessibilityRole::Button,
                    "Choice",
                    AccessibilityState::default(),
                )?,
            ),
            append(MENU, ITEM),
        ],
    )?;
    let snapshot = consumer(cx, &entity);
    assert!(
        published(&snapshot, TRIGGER).is_some(),
        "the page remains published"
    );
    assert!(published(&snapshot, ITEM).is_some());
    let inside = painted(cx, &entity, id(ITEM))
        .ok_or("item painted")?
        .center();
    events.borrow_mut().clear();
    // The same early layer hook handles every mouse button. It never consumes a passive dismiss.
    cx.simulate_mouse_down(
        point(px(400.0), px(350.0)),
        MouseButton::Right,
        Modifiers::default(),
    );
    cx.simulate_mouse_up(
        point(px(400.0), px(350.0)),
        MouseButton::Right,
        Modifiers::default(),
    );
    assert_eq!(
        events
            .borrow()
            .iter()
            .filter(|event| event.kind == EventKind::RequestClose)
            .count(),
        1
    );
    assert!(painted(cx, &entity, id(MENU)).is_none());
    assert!(painted(cx, &entity, id(ITEM)).is_none());
    let snapshot = consumer(cx, &entity);
    assert!(published(&snapshot, MENU).is_none());
    assert!(published(&snapshot, ITEM).is_none());
    assert!(published(&snapshot, TRIGGER).is_some());
    commit(
        cx,
        &entity,
        vec![Op::Patch {
            id: id(MENU),
            props: dekto_core::PropsPatch {
                view: dekto_core::Patch::Set(Layer::Popover(declaration(
                    PopoverNavigation::None,
                    id(TRIGGER),
                )))
                .into(),
                ..dekto_core::PropsPatch::default()
            },
        }],
    )?;
    assert!(published(&consumer(cx, &entity), MENU).is_none());
    events.borrow_mut().clear();
    cx.simulate_mouse_down(inside, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(inside, MouseButton::Left, Modifiers::default());
    assert!(
        !events
            .borrow()
            .iter()
            .any(|event| event.node == id(ITEM) || event.kind == EventKind::RequestClose)
    );
    Ok(())
}

#[test]
fn passive_content_and_padding_commit_composition_without_taking_focus() -> TestResult {
    use gpui::EntityInputHandler;
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let mut input = dekto_core::TextInputProps::default();
    *input.props.style = sized(100.0, 30.0);
    commit(
        cx,
        &entity,
        vec![
            Op::Create {
                id: id(TRIGGER),
                kind: Kind::TextInput(Box::new(input)),
            },
            append(0, TRIGGER),
            view(MENU, popover(PopoverNavigation::None, TRIGGER, None)),
            append(0, MENU),
            view(
                ITEM,
                item(
                    AccessibilityRole::Button,
                    "Choice",
                    AccessibilityState::default(),
                )?,
            ),
            append(MENU, ITEM),
            text(
                CHECKBOX,
                Props {
                    selectable: true,
                    style: sized(100.0, 20.0).into(),
                    ..Props::default()
                },
            ),
            append(MENU, CHECKBOX),
            raw(RADIO, "selectable"),
            append(CHECKBOX, RADIO),
        ],
    )?;
    cx.simulate_keystrokes("tab");
    let bounds = painted(cx, &entity, id(MENU)).ok_or("popup")?;
    let positions = [
        painted(cx, &entity, id(CHECKBOX))
            .ok_or("selectable text")?
            .center(),
        painted(cx, &entity, id(ITEM)).ok_or("item")?.center(),
        point(bounds.left() + px(5.0), bounds.bottom() - px(5.0)),
    ];
    for position in positions {
        cx.update(|window, cx| {
            entity.update(cx, |surface, cx| {
                surface.replace_and_mark_text_in_range(None, "marked", None, window, cx);
                assert!(
                    surface
                        .tree(cx)
                        .edit_state(id(TRIGGER))
                        .is_some_and(|state| state.marked_range().is_some())
                );
            });
        });
        cx.simulate_mouse_down(position, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_up(position, MouseButton::Left, Modifiers::default());
        cx.update(|_, cx| {
            let surface = entity.read(cx);
            assert_eq!(
                surface.renderer.focused_input(surface.tree(cx)),
                Some(id(TRIGGER))
            );
            assert!(
                surface
                    .tree(cx)
                    .edit_state(id(TRIGGER))
                    .is_some_and(|state| state.marked_range().is_none())
            );
        });
        // The unlabelled passive layer is transparent (CB-5); its content stays published.
        assert!(published(&consumer(cx, &entity), ITEM).is_some());
    }
    Ok(())
}
