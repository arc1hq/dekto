//! Scripted native focus across an asynchronous mounted reservoir.
use super::{fixtures::*, *};
use dekto_core::{
    ItemExtent, ListAxis, ListConfig, ListExtent, ListRowsRequest, ListRun, ListSplice,
};
use dekto_core::{Patch, PropsPatch};

const LIST: u64 = 65_536;
const ROW: u64 = 65_537;
const AFTER: u64 = 65_550;
const DESTINATION: u64 = 65_551;

fn declaration(count: u32, start: u32, mounted: u32, initial: bool) -> Result<Op, Box<dyn Error>> {
    Ok(Op::ListRows(Box::new(ListRowsRequest::new(
        id(LIST),
        1,
        count,
        vec![ListRun {
            start,
            count: mounted,
        }]
        .into(),
        if initial {
            vec![ListSplice {
                at: 0,
                remove: 0,
                insert: count,
            }]
            .into()
        } else {
            Box::default()
        },
    )?)))
}

fn fixture(count: u32, start: u32, windowed: bool) -> Result<Vec<Op>, Box<dyn Error>> {
    let mut ops = vec![
        view(
            LIST,
            Props {
                list: Some(Box::new(ListConfig {
                    outline: false,
                    reorder: false,
                    selection: None,
                    row_metadata: dekto_core::ListMetadata::default(),
                    windowed,
                    axis: ListAxis::Vertical,
                    extent: ListExtent::Fixed(ItemExtent::new(20.0)?),
                    overscan: None,
                    stick_to_end: false,
                })),
                style: sized(200.0, 100.0).into(),
                ..Default::default()
            },
        ),
        append(0, LIST),
        view(
            ROW,
            Props {
                focusable: true.into(),
                ..Default::default()
            },
        ),
        append(LIST, ROW),
        view(
            AFTER,
            Props {
                focusable: true.into(),
                ..Default::default()
            },
        ),
        append(0, AFTER),
    ];
    if windowed {
        ops.push(declaration(count, start, 1, true)?);
    }
    Ok(ops)
}

fn key(
    cx: &mut gpui::VisualTestContext,
    entity: &gpui::Entity<Surface>,
    reverse: bool,
    down: bool,
) -> Vec<Event> {
    cx.update(|_, cx| {
        entity.update(cx, |surface, cx| {
            surface.lease(cx, |renderer, core, _| {
                renderer.key(
                    &mut core.tree,
                    "tab",
                    dekto_core::Modifiers {
                        shift: reverse,
                        ..Default::default()
                    },
                    down,
                    false,
                )
            });
            cx.notify();
            surface.renderer.focus_events()
        })
    })
}

fn focus(cx: &mut gpui::VisualTestContext, entity: &gpui::Entity<Surface>, target: u64) {
    cx.update(|_, cx| {
        entity.update(cx, |surface, cx| {
            surface.renderer.budget_focus(surface.tree(cx), id(target));
            cx.notify();
        });
    });
}

fn target(cx: &mut gpui::VisualTestContext, entity: &gpui::Entity<Surface>) -> Option<NodeId> {
    cx.update(|_, cx| entity.read(cx).renderer.focus_state().target)
}

fn mount_destination(
    count: u32,
    start: u32,
    reverse: bool,
    focusable: bool,
) -> Result<Vec<Op>, Box<dyn Error>> {
    let destination = DESTINATION;
    Ok(vec![
        view(
            destination,
            Props {
                focusable: focusable.into(),
                ..Default::default()
            },
        ),
        if reverse {
            Op::Insert {
                parent: id(LIST),
                child: id(destination),
                before: id(ROW),
            }
        } else {
            append(LIST, destination)
        },
        declaration(count, start, 2, false)?,
    ])
}

#[::core::prelude::v1::test]
fn windowed_focus_waits_requests_completes_and_routes_key_up() -> TestResult {
    for reverse in [false, true] {
        let mut app = TestAppContext::single();
        let events = Rc::new(RefCell::new(Vec::new()));
        let recorded = events.clone();
        let (entity, cx) = app.add_active_window_view(|window, cx| {
            surface(
                Rc::new(move |event| recorded.borrow_mut().push(event)),
                window,
                cx,
            )
        });
        let start = if reverse { 50 } else { 0 };
        commit(cx, &entity, fixture(100, start, true)?)?;
        focus(cx, &entity, ROW);
        events.borrow_mut().clear();
        let down = key(cx, &entity, reverse, true);
        assert_eq!(target(cx, &entity), Some(id(ROW)));
        assert!(!down.iter().any(|event| event.kind == EventKind::Blur));
        let destination = if reverse { start - 1 } else { start + 1 };
        assert!(events.borrow().iter().any(|event| matches!(event.kind, EventKind::ListRange(range) if range.start() <= destination && range.end() > destination)));
        // A second press is consumed without advancing or adding another pending row.
        let second = key(cx, &entity, reverse, true);
        assert!(
            second
                .iter()
                .any(|event| event.node == id(ROW)
                    && matches!(event.kind, EventKind::KeyDown { .. }))
        );
        assert_eq!(target(cx, &entity), Some(id(ROW)));
        commit(
            cx,
            &entity,
            mount_destination(100, start - u32::from(reverse), reverse, true)?,
        )?;
        assert_eq!(target(cx, &entity), Some(id(DESTINATION)));
        let up = key(cx, &entity, reverse, false);
        assert!(up.iter().any(|event| event.node == id(ROW) && matches!(event.kind, EventKind::KeyUp { .. })));
    }
    Ok(())
}

#[::core::prelude::v1::test]
fn windowed_focus_cancellation_does_not_resume_after_mount() -> TestResult {
    for cancellation in ["pointer", "same_pointer", "focus", "hidden", "destroy"] {
        let mut app = TestAppContext::single();
        let (entity, cx) =
            app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
        commit(cx, &entity, fixture(100, 0, true)?)?;
        focus(cx, &entity, ROW);
        key(cx, &entity, false, true);
        match cancellation {
            "pointer" => cx.simulate_mouse_down(
                point(px(300.0), px(300.0)),
                MouseButton::Left,
                Modifiers::default(),
            ),
            "same_pointer" => cx.simulate_mouse_down(
                point(px(10.0), px(10.0)),
                MouseButton::Left,
                Modifiers::default(),
            ),
            "focus" => focus(cx, &entity, AFTER),
            "hidden" => commit(
                cx,
                &entity,
                vec![Op::Patch {
                    id: id(LIST),
                    props: PropsPatch {
                        hidden: Patch::Set(true),
                        ..Default::default()
                    },
                }],
            )?,
            "destroy" => commit(
                cx,
                &entity,
                vec![
                    Op::Remove {
                        parent: id(LIST),
                        child: id(ROW),
                    },
                    Op::Destroy { id: id(ROW) },
                    Op::ListRows(Box::new(ListRowsRequest::new(
                        id(LIST),
                        1,
                        100,
                        Box::default(),
                        Box::default(),
                    )?)),
                ],
            )?,
            _ => unreachable!("enumerated cases"),
        }
        if cancellation == "pointer" {
            assert_eq!(target(cx, &entity), Some(id(ROW)));
            assert!(cx.update(|_, cx| entity.read(cx).renderer.focus_state().visible));
        }
        if cancellation == "destroy" {
            assert_eq!(target(cx, &entity), None);
            continue;
        }
        commit(cx, &entity, mount_destination(100, 0, false, true)?)?;
        assert_eq!(
            target(cx, &entity),
            if cancellation == "focus" {
                Some(id(AFTER))
            } else if matches!(cancellation, "pointer" | "same_pointer") {
                Some(id(ROW))
            } else {
                None
            }
        );
    }
    Ok(())
}

#[::core::prelude::v1::test]
fn windowed_focus_at_logical_end_and_ordinary_lists_leave_normally() -> TestResult {
    for windowed in [false, true] {
        let mut app = TestAppContext::single();
        let (entity, cx) =
            app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
        commit(cx, &entity, fixture(1, 0, windowed)?)?;
        focus(cx, &entity, ROW);
        key(cx, &entity, false, true);
        assert_eq!(target(cx, &entity), Some(id(AFTER)));
        key(cx, &entity, true, true);
        assert_eq!(target(cx, &entity), Some(id(ROW)));
    }
    Ok(())
}

#[::core::prelude::v1::test]
fn windowed_focus_empty_destination_continues_normal_traversal() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    commit(cx, &entity, fixture(2, 0, true)?)?;
    focus(cx, &entity, ROW);
    key(cx, &entity, false, true);
    commit(cx, &entity, mount_destination(2, 0, false, false)?)?;
    assert_eq!(target(cx, &entity), Some(id(AFTER)));
    Ok(())
}

#[::core::prelude::v1::test]
fn windowed_focus_selects_first_descendant_in_preorder() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    commit(cx, &entity, fixture(100, 0, true)?)?;
    focus(cx, &entity, ROW);
    key(cx, &entity, false, true);
    let mut ops = mount_destination(100, 0, false, false)?;
    for child in [DESTINATION + 1, DESTINATION + 2] {
        ops.extend([
            view(
                child,
                Props {
                    focusable: true.into(),
                    ..Default::default()
                },
            ),
            append(DESTINATION, child),
        ]);
    }
    commit(cx, &entity, ops)?;
    assert_eq!(target(cx, &entity), Some(id(DESTINATION + 1)));
    Ok(())
}

#[::core::prelude::v1::test]
fn windowed_focus_count_shrink_cancels_pending_and_next_tab_leaves() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    commit(cx, &entity, fixture(100, 0, true)?)?;
    focus(cx, &entity, ROW);
    key(cx, &entity, false, true);
    commit(
        cx,
        &entity,
        vec![Op::ListRows(Box::new(ListRowsRequest::new(
            id(LIST),
            2,
            1,
            vec![ListRun { start: 0, count: 1 }].into(),
            vec![ListSplice {
                at: 1,
                remove: 99,
                insert: 0,
            }]
            .into(),
        )?))],
    )?;
    assert_eq!(target(cx, &entity), Some(id(ROW)));
    key(cx, &entity, false, true);
    assert_eq!(target(cx, &entity), Some(id(AFTER)));
    Ok(())
}

#[::core::prelude::v1::test]
fn windowed_focus_far_scroll_keeps_focused_row_pin() -> TestResult {
    let mut app = TestAppContext::single();
    let events = Rc::new(RefCell::new(Vec::new()));
    let recorded = events.clone();
    let (entity, cx) = app.add_active_window_view(|window, cx| {
        surface(
            Rc::new(move |event| recorded.borrow_mut().push(event)),
            window,
            cx,
        )
    });
    commit(cx, &entity, fixture(10_000, 0, true)?)?;
    focus(cx, &entity, ROW);
    events.borrow_mut().clear();
    cx.simulate_event(gpui::ScrollEvent {
        position: point(px(50.0), px(50.0)),
        delta: gpui::ScrollDelta::Pixels(point(px(0.0), px(-5_000.0))),
        ..Default::default()
    });
    assert_eq!(target(cx, &entity), Some(id(ROW)));
    assert!(events.borrow().iter().any(|event| matches!(event.kind, EventKind::ListRange(range) if range.start() > 100 && range.focus() == Some(0))));
    // A keyboard destination must be requested alongside the old, distant focus pin.
    events.borrow_mut().clear();
    key(cx, &entity, false, true);
    assert!(events.borrow().iter().any(|event| matches!(event.kind, EventKind::ListRange(range) if range.start() <= 1 && range.end() > 1)));
    Ok(())
}

#[::core::prelude::v1::test]
fn windowed_focus_dense_range_keeps_destination_and_independent_old_focus_pin() -> TestResult {
    let mut app = TestAppContext::single();
    let events = Rc::new(RefCell::new(Vec::new()));
    let recorded = events.clone();
    let (entity, cx) = app.add_active_window_view(|window, cx| {
        surface(
            Rc::new(move |event| recorded.borrow_mut().push(event)),
            window,
            cx,
        )
    });
    let mut ops = fixture(1_000_000, 0, true)?;
    if let Some(Op::Create {
        kind: Kind::View(props),
        ..
    }) = ops.first_mut()
    {
        props.list.as_mut().ok_or("list config")?.extent =
            ListExtent::Fixed(ItemExtent::new(0.001)?);
    }
    for child in DESTINATION..DESTINATION + 600 {
        ops.extend([view(child, Props::default()), append(LIST, child)]);
    }
    // Replace the initial declaration, keeping all construction in one atomic batch.
    ops.retain(|op| !matches!(op, Op::ListRows(_)));
    ops.push(declaration(1_000_000, 0, 601, true)?);
    commit(cx, &entity, ops)?;
    focus(cx, &entity, ROW);
    events.borrow_mut().clear();
    key(cx, &entity, false, true);
    assert_eq!(target(cx, &entity), Some(id(ROW)));
    assert!(events.borrow().iter().any(|event| matches!(event.kind, EventKind::ListRange(range) if range.start() <= 601 && range.end() > 601 && range.end() - range.start() <= dekto_core::MAX_REQUEST_ROWS && range.focus() == Some(0))));
    Ok(())
}

#[::core::prelude::v1::test]
fn windowed_focus_destroyed_list_cancels_pending() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    commit(cx, &entity, fixture(100, 0, true)?)?;
    focus(cx, &entity, ROW);
    key(cx, &entity, false, true);
    commit(
        cx,
        &entity,
        vec![
            Op::Remove {
                parent: id(0),
                child: id(LIST),
            },
            Op::Destroy { id: id(LIST) },
        ],
    )?;
    assert_eq!(target(cx, &entity), None);
    key(cx, &entity, false, true);
    assert_eq!(target(cx, &entity), Some(id(AFTER)));
    Ok(())
}

#[::core::prelude::v1::test]
fn million_row_tab_requests_and_reveals_the_last_row() -> TestResult {
    for measured in [false, true] {
        let mut app = TestAppContext::single();
        let events = Rc::new(RefCell::new(Vec::new()));
        let recorded = events.clone();
        let (entity, cx) = app.add_active_window_view(|window, cx| {
            surface(
                Rc::new(move |event| recorded.borrow_mut().push(event)),
                window,
                cx,
            )
        });
        let mut ops = fixture(1_000_000, 999_998, true)?;
        for op in &mut ops {
            if let Op::Create {
                id: node,
                kind: Kind::View(props),
            } = op
            {
                if *node == id(LIST) {
                    props.list = Some(Box::new(ListConfig {
                        outline: false,
                        row_metadata: dekto_core::ListMetadata::default(),
                        reorder: false,
                        selection: None,
                        windowed: true,
                        axis: ListAxis::Vertical,
                        extent: if measured {
                            ListExtent::Estimated(dekto_core::EstimatedItemExtent::new(25.0)?)
                        } else {
                            ListExtent::Fixed(ItemExtent::new(25.0)?)
                        },
                        overscan: None,
                        stick_to_end: false,
                    }));
                } else if *node == id(ROW) {
                    props.style = sized(200.0, 25.0).into();
                }
            }
        }
        commit(cx, &entity, ops)?;
        focus(cx, &entity, ROW);
        key(cx, &entity, false, true);
        assert!(events.borrow().iter().any(|event| matches!(event.kind,
            EventKind::ListRange(range) if range.start() <= 999_999 && range.end() == 1_000_000)));
        let mut mount = mount_destination(1_000_000, 999_998, false, true)?;
        if let Some(Op::Create {
            kind: Kind::View(props),
            ..
        }) = mount.first_mut()
        {
            props.style = sized(200.0, 25.0).into();
        }
        commit(cx, &entity, mount)?;
        for _ in 0..8 {
            cx.update(gpui::Window::simulate_next_frame);
            cx.run_until_parked();
        }
        assert_eq!(target(cx, &entity), Some(id(DESTINATION)));
        let bounds = painted(cx, &entity, id(DESTINATION)).ok_or("tail not painted")?;
        assert_eq!(f32::from(bounds.bottom()).to_bits(), 100.0_f32.to_bits());
        assert_eq!(
            cx.update(|_, cx| entity.read(cx).renderer.logical_scroll_offset(id(LIST)))
                .ok_or("offset missing")?
                .y
                .to_bits(),
            24_999_900.0_f64.to_bits()
        );
    }
    Ok(())
}
