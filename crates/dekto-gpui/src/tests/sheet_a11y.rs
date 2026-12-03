//! Sheet accessibility through the production surface (role, modal flag, placed
//! bounds, scope and cache) and the Close Window gate a presented sheet holds (SH-4).
use super::{consumer, control, published};
use crate::app_menu::{self, About, CloseWindow, Minimize, Recorded, Zoom};
use crate::retained::a11y::{ActionTarget, SharedSnapshot};
use crate::tests::{fixtures::*, *};
use dekto_core::{
    Accessibility, AccessibilityRole, AccessibilityText, Layer, ModalLayer, Patch, PopoverAlign,
    PopoverAnchor, PopoverInitialFocus, PopoverLayer, PopoverNavigation, PopoverSide, PropsPatch,
    SheetLayer,
};
use gpui::Action;
use gpui::accesskit::{self, Role};
use std::time::Duration;

// Creation order: core requires every new ID to exceed the last one.
const PAGE: u64 = 65_536;
const SHEET: u64 = 65_537;
const CHILD: u64 = 65_538;
const LATER_PAGE: u64 = 65_539;
const OTHER: u64 = 65_540;

fn sheet(open: bool, accessibility: Option<Accessibility>) -> Props {
    Props {
        view: Layer::Sheet(SheetLayer { open }).into(),
        style: sized(200.0, 100.0).into(),
        accessibility: accessibility.map(Box::new),
        ..Props::default()
    }
}

fn labelled(label: &str, role: Option<AccessibilityRole>) -> Result<Accessibility, Box<dyn Error>> {
    Ok(Accessibility {
        role,
        label: AccessibilityText::new(label.into())?,
        ..Accessibility::default()
    })
}

fn set_open(node: u64, open: bool) -> Op {
    Op::Patch {
        id: id(node),
        props: PropsPatch {
            view: Patch::Set(Layer::Sheet(SheetLayer { open })).into(),
            ..PropsPatch::default()
        },
    }
}

fn modal() -> Props {
    Props {
        view: Layer::Modal(ModalLayer::default()).into(),
        ..Props::default()
    }
}

fn popover(anchor: u64) -> Props {
    Props {
        view: Layer::Popover(PopoverLayer {
            anchor: PopoverAnchor::Node(id(anchor)),
            side: PopoverSide::Bottom,
            align: PopoverAlign::Start,
            offset: NonNegative::ZERO,
            match_width: false,
            navigation: PopoverNavigation::Menu,
            initial_focus: PopoverInitialFocus::First,
        })
        .into(),
        style: sized(100.0, 80.0).into(),
        ..Props::default()
    }
}

fn advance(cx: &mut gpui::VisualTestContext, milliseconds: u64) {
    cx.background_executor
        .advance_clock(Duration::from_millis(milliseconds));
    while cx.background_executor.tick() {}
}

fn frame(cx: &mut gpui::VisualTestContext) {
    cx.update(|window, _| window.refresh());
}

/// A page control, an open 200 by 100 sheet holding an 80 by 30 control, and a page
/// control after the sheet in root order, in a 640 by 480 window.
fn mounted(
    app: &mut TestAppContext,
    accessibility: Option<Accessibility>,
) -> Result<(gpui::Entity<Surface>, &mut gpui::VisualTestContext), Box<dyn Error>> {
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    cx.simulate_resize(size(px(640.0), px(480.0)));
    commit(
        cx,
        &entity,
        vec![
            view(PAGE, control()),
            append(0, PAGE),
            view(SHEET, sheet(true, accessibility)),
            append(0, SHEET),
            view(CHILD, control()),
            append(SHEET, CHILD),
            view(LATER_PAGE, control()),
            append(0, LATER_PAGE),
        ],
    )?;
    Ok((entity, cx))
}

/// The device-pixel rectangle of the logical box at `x`, `y` sized `width` by `height`.
fn device(
    cx: &mut gpui::VisualTestContext,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
) -> accesskit::Rect {
    let scale = cx.update(|window, _| f64::from(window.scale_factor()));
    accesskit::Rect::new(
        x * scale,
        y * scale,
        (x + width) * scale,
        (y + height) * scale,
    )
}

/// The painted box of `node`, in device pixels.
fn painted_rect(
    cx: &mut gpui::VisualTestContext,
    entity: &gpui::Entity<Surface>,
    node: u64,
) -> Option<accesskit::Rect> {
    let bounds = painted(cx, entity, id(node))?;
    let logical = |value: gpui::Pixels| f64::from(f32::from(value));
    Some(device(
        cx,
        logical(bounds.origin.x),
        logical(bounds.origin.y),
        logical(bounds.size.width),
        logical(bounds.size.height),
    ))
}

/// Published bounds of the sheet and its child in a fresh snapshot.
fn published_boxes(
    cx: &mut gpui::VisualTestContext,
    entity: &gpui::Entity<Surface>,
) -> (Option<accesskit::Rect>, Option<accesskit::Rect>) {
    let tree = consumer(cx, entity);
    (
        published(&tree, SHEET).and_then(|node| node.bounding_box()),
        published(&tree, CHILD).and_then(|node| node.bounding_box()),
    )
}

#[test]
fn sheet_publishes_a_modal_dialog_and_a_declared_role_wins() -> TestResult {
    for declared in [
        None,
        Some(AccessibilityRole::Dialog),
        Some(AccessibilityRole::AlertDialog),
    ] {
        let mut app = TestAppContext::single();
        let (entity, cx) = mounted(&mut app, Some(labelled("Rename file", declared)?))?;
        let tree = consumer(cx, &entity);
        let dialog = published(&tree, SHEET).ok_or("sheet is published")?;
        assert_eq!(
            dialog.role(),
            if declared == Some(AccessibilityRole::AlertDialog) {
                Role::AlertDialog
            } else {
                Role::Dialog
            }
        );
        assert!(dialog.data().is_modal(), "{declared:?}");
        assert_eq!(dialog.label().as_deref(), Some("Rename file"));
        assert_eq!(
            tree.state().focus().map(|node| node.locate().0.0),
            Some(CHILD)
        );
    }
    Ok(())
}

#[test]
fn bounds_are_the_placed_panel_during_the_fade_after_it_and_at_a_resize() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) = mounted(&mut app, None)?;
    // (640 - 200) / 2 = 220 and (480 - 100) / 2 = 190; the child is the panel's first
    // flex child, at its top-left.
    let panel = device(cx, 220.0, 190.0, 200.0, 100.0);
    let child = device(cx, 220.0, 190.0, 80.0, 30.0);
    // The first drawn frame starts the entry at shown 0; then mid-fade and settled.
    for elapsed in [0, 125, 125, 250] {
        advance(cx, elapsed);
        frame(cx);
        assert_eq!(
            published_boxes(cx, &entity),
            (Some(panel), Some(child)),
            "{elapsed}"
        );
        assert_eq!(painted_rect(cx, &entity, SHEET), Some(panel));
        assert_eq!(painted_rect(cx, &entity, CHILD), Some(child));
    }
    cx.simulate_resize(size(px(800.0), px(600.0)));
    let panel = device(cx, 300.0, 250.0, 200.0, 100.0);
    let child = device(cx, 300.0, 250.0, 80.0, 30.0);
    assert_eq!(published_boxes(cx, &entity), (Some(panel), Some(child)));
    assert_eq!(painted_rect(cx, &entity, SHEET), Some(panel));
    Ok(())
}

#[test]
fn cached_snapshots_follow_the_placed_panel_across_a_resize() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) = mounted(&mut app, None)?;
    advance(cx, 250);
    frame(cx);
    let shared = SharedSnapshot::default();
    let cached = |cx: &mut gpui::VisualTestContext| {
        cx.update(|window, cx| {
            let viewport = Bounds::new(point(px(0.0), px(0.0)), window.viewport_size());
            let scale = window.scale_factor();
            entity.update(cx, |surface, _| {
                // A changed frame builds without caching; the quiet frame after it caches.
                shared.build(&surface.tree, &mut surface.renderer, viewport, scale);
                shared.build(&surface.tree, &mut surface.renderer, viewport, scale);
                surface
                    .renderer
                    .cached_accessibility_node(ActionTarget::Node(id(SHEET)))
                    .and_then(|node| node.bounds())
            })
        })
    };
    assert_eq!(cached(cx), Some(device(cx, 220.0, 190.0, 200.0, 100.0)));
    cx.simulate_resize(size(px(800.0), px(600.0)));
    assert_eq!(cached(cx), Some(device(cx, 300.0, 250.0, 200.0, 100.0)));
    Ok(())
}

#[test]
fn oversize_panel_publishes_inside_the_margins_as_it_paints() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    cx.simulate_resize(size(px(640.0), px(480.0)));
    let mut oversize = sheet(true, None);
    oversize.style = Style {
        min_width: Some(Length::Points(NonNegative::new(700.0)?)),
        ..sized(100.0, 100.0)
    }
    .into();
    commit(cx, &entity, vec![view(SHEET, oversize), append(0, SHEET)])?;
    advance(cx, 250);
    frame(cx);
    // Placed at the left margin, 700 wide, clipped where paint clips it: x 20 to 620.
    let tree = consumer(cx, &entity);
    let published = published(&tree, SHEET).and_then(|node| node.bounding_box());
    assert_eq!(published, Some(device(cx, 20.0, 190.0, 600.0, 100.0)));
    Ok(())
}

#[test]
fn background_is_omitted_while_the_sheet_blocks_and_scope_changes_rebuild() -> TestResult {
    // Created after the page, so above its IDs.
    const LATE_SHEET: u64 = OTHER;
    const LATE_CHILD: u64 = OTHER + 1;
    // Pressable but not focusable, so no focus move (part of the cache key) hides
    // whether the scope change alone invalidates the cache.
    let pressable = || Props {
        press: true,
        style: sized(80.0, 30.0).into(),
        ..Props::default()
    };
    let mut app = TestAppContext::single();
    let events = Rc::new(RefCell::new(Vec::new()));
    let recorded = events.clone();
    let (entity, cx) = app.add_active_window_view(move |window, cx| {
        surface(
            Rc::new(move |event| recorded.borrow_mut().push(event.kind)),
            window,
            cx,
        )
    });
    commit(
        cx,
        &entity,
        vec![
            view(PAGE, pressable()),
            append(0, PAGE),
            view(LATER_PAGE, pressable()),
            append(0, LATER_PAGE),
        ],
    )?;
    let shared = SharedSnapshot::default();
    let builds = |cx: &mut gpui::VisualTestContext| {
        cx.update(|_, cx| {
            entity.update(cx, |surface, _| {
                shared.build(&surface.tree, &mut surface.renderer, Bounds::default(), 1.0);
                surface.renderer.counters().a11y_builds
            })
        })
    };
    // A changed frame builds once without caching and the quiet frame after it builds
    // the cache once; later quiet frames reuse it. Returns the settled count.
    let invalidated = |cx: &mut gpui::VisualTestContext, before: u64| {
        assert_eq!(builds(cx), before + 1, "the change invalidates the cache");
        assert_eq!(builds(cx), before + 2);
        assert_eq!(builds(cx), before + 2, "quiet frames reuse the cache");
        before + 2
    };
    let scope = |cx: &mut gpui::VisualTestContext| {
        let tree = consumer(cx, &entity);
        [PAGE, LATER_PAGE, LATE_SHEET, LATE_CHILD].map(|node| published(&tree, node).is_some())
    };
    builds(cx);
    let quiet = builds(cx);
    assert_eq!(builds(cx), quiet);
    assert_eq!(scope(cx), [true, true, false, false]);
    // Opening: the page before and after the sheet in root order is omitted.
    commit(
        cx,
        &entity,
        vec![
            view(LATE_SHEET, sheet(true, None)),
            append(0, LATE_SHEET),
            view(LATE_CHILD, pressable()),
            append(LATE_SHEET, LATE_CHILD),
        ],
    )?;
    let opened = invalidated(cx, quiet);
    assert_eq!(scope(cx), [false, false, true, true]);
    // Fade frames change nothing the snapshot publishes.
    advance(cx, 125);
    frame(cx);
    advance(cx, 125);
    frame(cx);
    assert_eq!(builds(cx), opened);
    assert_eq!(scope(cx), [false, false, true, true]);
    // Closing: the scope returns at apply, as for a modal, and the closing panel is no
    // longer published although its exit still paints.
    commit(cx, &entity, vec![set_open(LATE_SHEET, false)])?;
    let closed = invalidated(cx, opened);
    assert_eq!(scope(cx), [true, true, false, false]);
    // Dismissal, then the removal JS sends after it.
    advance(cx, 200);
    assert_eq!(
        events
            .borrow()
            .iter()
            .filter(|kind| **kind == EventKind::Dismiss)
            .count(),
        1
    );
    let dismissed = builds(cx);
    // The closed panel was already unpublished, so dismissal alone changes nothing.
    assert_eq!(dismissed, closed);
    assert_eq!(builds(cx), dismissed);
    assert_eq!(scope(cx), [true, true, false, false]);
    commit(
        cx,
        &entity,
        vec![Op::Remove {
            parent: id(0),
            child: id(LATE_SHEET),
        }],
    )?;
    invalidated(cx, dismissed);
    assert_eq!(scope(cx), [true, true, false, false]);
    Ok(())
}

/// A Surface window holding a page control, its recorded window effects and the kinds
/// of the events it posted.
struct MenuWindow<'app> {
    entity: gpui::Entity<Surface>,
    cx: &'app mut gpui::VisualTestContext,
    effects: Rc<Recorded>,
    events: Rc<RefCell<Vec<EventKind>>>,
}

/// A focused Surface window with the app menu installed and the alert controller that
/// registers About, holding a page control.
fn menu_window(app: &mut TestAppContext) -> Result<MenuWindow<'_>, Box<dyn Error>> {
    let effects = Rc::new(Recorded::default());
    app.update(|cx| app_menu::install(cx, "Notes", effects.clone()))?;
    let events = Rc::new(RefCell::new(Vec::new()));
    let recorded = events.clone();
    let (entity, cx) = app.add_active_window_view(move |window, cx| {
        surface(
            Rc::new(move |event| recorded.borrow_mut().push(event.kind)),
            window,
            cx,
        )
    });
    let window = cx.update(|window, _| window.window_handle());
    let handle = window
        .downcast::<Surface>()
        .ok_or("the window holds a Surface")?;
    // Outside a window update, where the Surface window can be read.
    cx.cx.update(|cx| {
        crate::prompt::Controller::install(
            cx,
            handle,
            id(0),
            crate::prompt::native(),
            Rc::new(|_, _| {}),
        );
    });
    commit(cx, &entity, vec![view(PAGE, control()), append(0, PAGE)])?;
    cx.update(|window, _| {
        window.activate_window();
        window.refresh();
    });
    cx.run_until_parked();
    Ok(MenuWindow {
        entity,
        cx,
        effects,
        events,
    })
}

/// Availability of Close Window, About, Minimize and Zoom after the latest render.
fn window_items(cx: &mut gpui::VisualTestContext) -> [bool; 4] {
    cx.run_until_parked();
    // Outside a window update, as the native menu validates its items.
    cx.cx.update(|cx| {
        [&CloseWindow as &dyn Action, &About, &Minimize, &Zoom]
            .map(|action| cx.is_action_available(action))
    })
}

const ALL: [bool; 4] = [true, true, true, true];
const WITHOUT_CLOSE: [bool; 4] = [false, true, true, true];

#[test]
fn close_window_is_withdrawn_while_a_sheet_is_presented_and_restored_at_dismiss() -> TestResult {
    let mut app = TestAppContext::single();
    let MenuWindow {
        entity,
        cx,
        effects,
        events,
    } = menu_window(&mut app)?;
    assert_eq!(window_items(cx), ALL);
    commit(
        cx,
        &entity,
        vec![view(SHEET, sheet(true, None)), append(0, SHEET)],
    )?;
    assert_eq!(window_items(cx), WITHOUT_CLOSE);
    advance(cx, 250);
    frame(cx);
    assert_eq!(window_items(cx), WITHOUT_CLOSE);
    // ⌘W while withdrawn does nothing; Minimize and Zoom still run.
    cx.dispatch_action(CloseWindow);
    cx.dispatch_action(Minimize);
    cx.dispatch_action(Zoom);
    assert_eq!(cx.cx.update(|cx| cx.windows().len()), 1);
    assert_eq!((effects.minimizes.get(), effects.zooms.get()), (1, 1));
    // `open:false` starts the exit; the sheet is still on screen until `dismiss`.
    commit(cx, &entity, vec![set_open(SHEET, false)])?;
    assert_eq!(window_items(cx), WITHOUT_CLOSE);
    advance(cx, 100);
    frame(cx);
    assert_eq!(window_items(cx), WITHOUT_CLOSE);
    assert!(!events.borrow().contains(&EventKind::Dismiss));
    advance(cx, 100);
    assert!(events.borrow().contains(&EventKind::Dismiss));
    assert_eq!(window_items(cx), ALL);
    // Reopening withdraws it again, and removal after a dismissal keeps it.
    commit(cx, &entity, vec![set_open(SHEET, true)])?;
    assert_eq!(window_items(cx), WITHOUT_CLOSE);
    commit(cx, &entity, vec![set_open(SHEET, false)])?;
    advance(cx, 200);
    commit(
        cx,
        &entity,
        vec![Op::Remove {
            parent: id(0),
            child: id(SHEET),
        }],
    )?;
    assert_eq!(window_items(cx), ALL);
    Ok(())
}

#[test]
fn a_modal_a_popover_or_a_hidden_sheet_does_not_withdraw_close_window() -> TestResult {
    let mut app = TestAppContext::single();
    let MenuWindow { entity, cx, .. } = menu_window(&mut app)?;
    commit(cx, &entity, vec![view(OTHER, modal()), append(0, OTHER)])?;
    assert_eq!(window_items(cx), ALL);
    commit(
        cx,
        &entity,
        vec![
            Op::Remove {
                parent: id(0),
                child: id(OTHER),
            },
            Op::Destroy { id: id(OTHER) },
        ],
    )?;
    // A popover anchored on the page.
    commit(
        cx,
        &entity,
        vec![view(OTHER + 1, popover(PAGE)), append(0, OTHER + 1)],
    )?;
    assert_eq!(window_items(cx), ALL);
    commit(
        cx,
        &entity,
        vec![
            Op::Remove {
                parent: id(0),
                child: id(OTHER + 1),
            },
            Op::Destroy { id: id(OTHER + 1) },
        ],
    )?;
    // An open sheet declared hidden is not on screen.
    let mut hidden = sheet(true, None);
    hidden.hidden = true;
    commit(
        cx,
        &entity,
        vec![view(OTHER + 2, hidden), append(0, OTHER + 2)],
    )?;
    assert_eq!(window_items(cx), ALL);
    Ok(())
}

#[test]
fn a_popover_or_modal_above_a_sheet_keeps_close_window_withdrawn() -> TestResult {
    let mut app = TestAppContext::single();
    let MenuWindow { entity, cx, .. } = menu_window(&mut app)?;
    commit(
        cx,
        &entity,
        vec![
            view(SHEET, sheet(true, None)),
            append(0, SHEET),
            view(CHILD, control()),
            append(SHEET, CHILD),
        ],
    )?;
    advance(cx, 250);
    frame(cx);
    // A Picker's menu anchored inside the sheet is the topmost blocking layer.
    commit(
        cx,
        &entity,
        vec![view(OTHER, popover(CHILD)), append(0, OTHER)],
    )?;
    assert_eq!(window_items(cx), WITHOUT_CLOSE);
    commit(
        cx,
        &entity,
        vec![view(OTHER + 1, modal()), append(0, OTHER + 1)],
    )?;
    assert_eq!(window_items(cx), WITHOUT_CLOSE);
    Ok(())
}

fn record_close_button(
    entity: &gpui::Entity<Surface>,
    cx: &mut gpui::VisualTestContext,
) -> Rc<RefCell<Vec<bool>>> {
    let calls = Rc::new(RefCell::new(Vec::new()));
    let recorded = calls.clone();
    entity.update(cx, |surface, _| {
        surface.close_button_effect =
            Rc::new(move |_, enabled| recorded.borrow_mut().push(enabled));
    });
    calls
}

#[test]
fn close_button_changes_once_per_presentation_not_per_frame_or_stacked_layer() -> TestResult {
    let mut app = TestAppContext::single();
    let MenuWindow { entity, cx, .. } = menu_window(&mut app)?;
    let calls = record_close_button(&entity, cx);
    frame(cx);
    assert!(calls.borrow().is_empty());
    commit(
        cx,
        &entity,
        vec![
            view(SHEET, sheet(true, None)),
            append(0, SHEET),
            view(CHILD, control()),
            append(SHEET, CHILD),
        ],
    )?;
    assert_eq!(*calls.borrow(), [false]);
    for milliseconds in [125, 125, 500] {
        advance(cx, milliseconds);
        frame(cx);
        assert_eq!(*calls.borrow(), [false]);
    }
    // A Picker and a modal over the sheet must not release the button.
    commit(
        cx,
        &entity,
        vec![
            view(OTHER, popover(CHILD)),
            append(0, OTHER),
            view(OTHER + 1, modal()),
            append(0, OTHER + 1),
        ],
    )?;
    assert_eq!(*calls.borrow(), [false]);
    // Replace one sheet with another in the same commit; their fades overlap.
    commit(
        cx,
        &entity,
        vec![
            set_open(SHEET, false),
            view(OTHER + 2, sheet(true, None)),
            append(0, OTHER + 2),
        ],
    )?;
    advance(cx, 200);
    frame(cx);
    assert_eq!(*calls.borrow(), [false]);
    commit(cx, &entity, vec![set_open(OTHER + 2, false)])?;
    advance(cx, 100);
    frame(cx);
    assert_eq!(*calls.borrow(), [false]);
    advance(cx, 100);
    frame(cx);
    assert_eq!(*calls.borrow(), [false, true]);
    frame(cx);
    assert_eq!(*calls.borrow(), [false, true]);
    Ok(())
}

#[test]
fn close_button_ignores_modal_popover_and_hidden_sheet_without_a_window_menu() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let calls = record_close_button(&entity, cx);
    let mut hidden = sheet(true, None);
    hidden.hidden = true;
    commit(
        cx,
        &entity,
        vec![
            view(PAGE, control()),
            append(0, PAGE),
            view(SHEET, hidden),
            append(0, SHEET),
            view(OTHER, modal()),
            append(0, OTHER),
            view(OTHER + 1, popover(PAGE)),
            append(0, OTHER + 1),
        ],
    )?;
    assert!(calls.borrow().is_empty());
    // Chrome must work even when no application menu was installed.
    commit(
        cx,
        &entity,
        vec![Op::Patch {
            id: id(SHEET),
            props: PropsPatch {
                hidden: Patch::Set(false),
                ..PropsPatch::default()
            },
        }],
    )?;
    assert_eq!(*calls.borrow(), [false]);
    Ok(())
}

#[test]
fn close_button_defers_to_alert_then_reconciles_the_remaining_sheet() -> TestResult {
    let mut app = TestAppContext::single();
    let MenuWindow { entity, cx, .. } = menu_window(&mut app)?;
    let calls = record_close_button(&entity, cx);
    let alert = entity.read_with(cx, |surface, _| surface.alert_open.clone());
    commit(
        cx,
        &entity,
        vec![view(SHEET, sheet(true, None)), append(0, SHEET)],
    )?;
    assert_eq!(*calls.borrow(), [false]);
    alert.set(true);
    frame(cx);
    assert_eq!(*calls.borrow(), [false]);
    alert.set(false);
    frame(cx);
    // AppKit may have restored enabled at alert teardown, so reassert disabled.
    assert_eq!(*calls.borrow(), [false, false]);
    alert.set(true);
    frame(cx);
    commit(cx, &entity, vec![set_open(SHEET, false)])?;
    advance(cx, 200);
    frame(cx);
    assert_eq!(*calls.borrow(), [false, false]);
    alert.set(false);
    frame(cx);
    assert_eq!(*calls.borrow(), [false, false, true]);
    // A sheet opened underneath an alert is applied only when AppKit relinquishes it.
    alert.set(true);
    frame(cx);
    commit(cx, &entity, vec![set_open(SHEET, true)])?;
    assert_eq!(*calls.borrow(), [false, false, true]);
    alert.set(false);
    frame(cx);
    assert_eq!(*calls.borrow(), [false, false, true, false]);
    Ok(())
}

#[test]
fn close_window_rechecks_a_sheet_commit_before_the_next_render() -> TestResult {
    let mut app = TestAppContext::single();
    let MenuWindow { entity, cx, .. } = menu_window(&mut app)?;
    assert_eq!(window_items(cx), ALL);
    cx.update(|window, cx| {
        entity.update(cx, |surface, cx| {
            surface.apply(
                batch(vec![view(SHEET, sheet(true, None)), append(0, SHEET)]),
                cx,
            )
        })?;
        // Dispatch against the old rendered listener before GPUI draws the commit.
        window.dispatch_action(Box::new(CloseWindow), cx);
        Ok::<(), dekto_core::ApplyError>(())
    })?;
    cx.run_until_parked();
    assert_eq!(cx.cx.update(|cx| cx.windows().len()), 1);
    Ok(())
}
