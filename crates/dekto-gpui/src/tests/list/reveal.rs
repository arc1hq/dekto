//! Pending focus reveals: a placeholder until a later frame reveals and holds the target,
//! with budgets, cancellation and arrival order.
use super::*;

/// The far reveal target of the pending-focus tests.
const TARGET: u64 = FIRST + 500;

const RING: [u8; 4] = [255, 0, 0, 255];

/// 1000 rows that measure 1 point under a 2-point estimate, except `TARGET`, which
/// measures 40. Every row draws a red focus ring while it is keyboard-focused.
fn reveal_rows() -> Result<Vec<Op>, Box<dyn Error>> {
    let mut ops = tiny_measured_rows(1000, 1.0)?;
    for op in &mut ops {
        if let Op::Create {
            id: node,
            kind: Kind::View(props),
        } = op
            && *node != id(LIST)
        {
            props.focus_style = dekto_core::Overlay::new(Style {
                background: Some(Color::from(RING).into()),
                ..Style::default()
            });
            if *node == id(TARGET) {
                props.style.height = Some(points(40.0));
            }
        }
    }
    Ok(ops)
}

/// Whether the latest scene holds any focus-ring quad.
fn ring_painted(cx: &mut gpui::VisualTestContext) -> bool {
    cx.update(|window, _| {
        window.painted_quads().iter().any(|quad| {
            quad.background.as_solid().is_some_and(|colour| {
                let rgba = gpui::Rgba::from(colour);
                rgba.r > 0.99 && rgba.g < 0.01 && rgba.b < 0.01 && rgba.a > 0.99
            })
        })
    })
}

/// Whether any row has a hit region at `y` in the latest frame.
fn row_hit(cx: &mut gpui::VisualTestContext, entity: &gpui::Entity<Surface>, y: f32) -> bool {
    cx.update(|_, cx| {
        entity
            .read(cx)
            .renderer
            .hit_regions_at(point(px(50.0), px(y)))
            .iter()
            .any(|node| node.get() >= FIRST)
    })
}

/// Presses and releases at `y`, returning whether anything took the press.
fn press_hits(cx: &mut gpui::VisualTestContext, entity: &gpui::Entity<Surface>, y: f32) -> bool {
    cx.update(|_, cx| {
        entity.update(cx, |surface, cx| {
            let position = point(px(50.0), px(y));
            surface.renderer.press(surface.tree(cx), position);
            let pressed = !surface.renderer.pressed().is_empty();
            let released = surface
                .renderer
                .release(surface.tree(cx), position, true)
                .target
                .is_some();
            pressed || released
        })
    })
}

/// Spends the first frame's 32 tokens on the top rows, then focuses `TARGET` in a
/// retry of that frame, as a paint-time rehover that changed layout runs it. The
/// target's row cannot get a token, so its reveal stays pending.
fn pending_reveal(cx: &mut gpui::VisualTestContext, entity: &gpui::Entity<Surface>) -> TestResult {
    pending_reveal_after(cx, entity, reveal_rows()?)
}

/// `pending_reveal` over the mount `ops`, which extend `reveal_rows`.
fn pending_reveal_after(
    cx: &mut gpui::VisualTestContext,
    entity: &gpui::Entity<Surface>,
    ops: Vec<Op>,
) -> TestResult {
    estimated_commit(cx, entity, ops, 2.0)?;
    let spent = cx.update(|_, cx| entity.read(cx).renderer.row_work().rows);
    assert_eq!(spent.len(), 32);
    cx.update(|_, cx| {
        entity.update(cx, |surface, cx| {
            surface.renderer.budget_focus(surface.tree(cx), id(TARGET));
            surface.renderer.queue_measurement_retry();
            surface.renderer.focus_events();
            cx.notify();
        });
    });
    cx.run_until_parked();
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).renderer.row_work().rows),
        spent,
        "a retry neither resets nor replaces the frame's tokens"
    );
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).renderer.reveal_state()),
        Reveal::pending(id(TARGET))
    );
    // Index arithmetic already aligned the estimated row's end: 32 measured rows of 1
    // point and 468 estimated rows of 2 put it at 968..970 in a 100-point viewport.
    assert_offset(cx, entity, 870.0);
    Ok(())
}

#[::core::prelude::v1::test]
fn pending_focus_reveal_is_a_placeholder_until_a_later_frame_reveals_and_holds_it() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = TestWindow::open(&mut app);
    let (entity, cx) = (window.entity.clone(), &mut window.cx);
    pending_reveal(cx, &entity)?;
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).renderer.focus_state()),
        FocusState::shown(id(TARGET)),
        "focus itself moved at once"
    );
    assert!(painted(cx, &entity, id(TARGET)).is_none());
    assert!(
        !ring_painted(cx),
        "a pending placeholder draws no focus ring"
    );
    assert!(!row_hit(cx, &entity, 99.0), "nor has a hit target");

    assert_eq!(cx.update(gpui::Window::simulate_next_frame), 1);
    cx.run_until_parked();
    let computations = cx.update(|_, cx| entity.read(cx).renderer.row_work().rows);
    assert!(
        computations.len() <= 32,
        "the reveal pass shares the frame's tokens"
    );
    assert_eq!(computations.first(), Some(&id(TARGET)));
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).renderer.reveal_state()),
        Reveal::held(id(TARGET))
    );
    let bounds = painted(cx, &entity, id(TARGET)).ok_or("revealed row missing")?;
    // It was below the viewport, so its measured box is aligned to the viewport's end.
    assert_eq!((bounds.top(), bounds.bottom()), (px(60.0), px(100.0)));
    assert!(ring_painted(cx));
    assert!(row_hit(cx, &entity, 80.0));

    // Rows above it keep shrinking from their estimate; the revealed row holds still.
    let mut settled = false;
    for _ in 0..16 {
        if cx.update(gpui::Window::simulate_next_frame) == 0 {
            settled = true;
            break;
        }
        cx.run_until_parked();
        assert!(cx.update(|_, cx| entity.read(cx).renderer.row_work().rows.len()) <= 32);
        assert_eq!(top(cx, &entity, TARGET), Some(60.0));
    }
    assert!(settled, "continuations stop once the window is ready");
    assert_eq!(top(cx, &entity, TARGET), Some(60.0));
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).renderer.reveal_state()),
        Reveal::IDLE
    );
    Ok(())
}

#[::core::prelude::v1::test]
fn newer_navigation_cancels_an_obsolete_pending_reveal() -> TestResult {
    use crate::retained::a11y::AccessibilityAction;
    for navigation in ["wheel", "scroll into view", "tab", "press"] {
        let mut app = TestAppContext::single();
        let mut window = TestWindow::open(&mut app);
        let (entity, cx) = (window.entity.clone(), &mut window.cx);
        pending_reveal(cx, &entity)?;
        let expected_focus = match navigation {
            "wheel" => {
                wheel(cx, -800.0, false);
                Some(TARGET)
            }
            "press" => {
                // The placeholder takes no press; focus stays while its pending reveal cancels.
                assert!(!press_hits(cx, &entity, 99.0));
                cx.update(|_, cx| entity.update(cx, |_, cx| cx.notify()));
                cx.run_until_parked();
                Some(TARGET)
            }
            "scroll into view" => {
                assert!(cx.update(|_, cx| {
                    entity.update(cx, |surface, cx| {
                        cx.notify();
                        surface.lease(cx, |renderer, core, _| {
                            renderer.accessibility_action(
                                &mut core.tree,
                                id(FIRST + 10),
                                AccessibilityAction::ScrollIntoView,
                            )
                        })
                    })
                }));
                cx.run_until_parked();
                Some(TARGET)
            }
            _ => {
                assert_eq!(tab(cx, &entity), vec![id(TARGET + 1)]);
                cx.run_until_parked();
                Some(TARGET + 1)
            }
        };
        for _ in 0..16 {
            if cx.update(gpui::Window::simulate_next_frame) == 0 {
                break;
            }
            cx.run_until_parked();
        }
        assert_eq!(
            cx.update(|_, cx| entity.read(cx).renderer.focus_state()),
            expected_focus.map_or(FocusState::default(), |row| FocusState::shown(id(row))),
            "{navigation}: focus stays as the focus model says"
        );
        assert_eq!(
            cx.update(|_, cx| entity.read(cx).renderer.reveal_state()),
            Reveal::IDLE,
            "{navigation}"
        );
        match navigation {
            "wheel" => {
                // The user's position stands; the old reveal never snaps back.
                assert!(painted(cx, &entity, id(TARGET)).is_none());
                assert!(anchored_offset(cx, &entity) < 200.0);
            }
            "press" => {
                assert!(
                    painted(cx, &entity, id(TARGET)).is_some(),
                    "now measured in place"
                );
                assert!(ring_painted(cx));
            }
            "scroll into view" => {
                assert!(painted(cx, &entity, id(TARGET)).is_none());
                assert_eq!(top(cx, &entity, FIRST + 10), Some(0.0));
            }
            _ => {
                assert!(painted(cx, &entity, id(TARGET + 1)).is_some());
            }
        }
    }
    Ok(())
}

#[::core::prelude::v1::test]
fn a_focused_row_that_turns_stale_draws_no_ring_until_it_is_ready_again() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = TestWindow::open(&mut app);
    let (entity, cx) = (window.entity.clone(), &mut window.cx);
    let mut ops = tiny_measured_rows(100, 1.0)?;
    for op in &mut ops {
        if let Op::Create {
            id: node,
            kind: Kind::View(props),
        } = op
            && *node != id(LIST)
        {
            props.focus_style = dekto_core::Overlay::new(Style {
                background: Some(Color::from(RING).into()),
                ..Style::default()
            });
        }
    }
    estimated_commit(cx, &entity, ops, 1.0)?;
    cx.update(|_, cx| {
        entity.update(cx, |surface, cx| {
            surface
                .renderer
                .budget_focus(surface.tree(cx), id(FIRST + 90));
            cx.notify();
        });
    });
    cx.run_until_parked();
    while cx.update(gpui::Window::simulate_next_frame) != 0 {
        cx.run_until_parked();
    }
    assert!(painted(cx, &entity, id(FIRST + 90)).is_some());
    assert!(ring_painted(cx));
    // A new cross size makes every row stale; 32 tokens do not reach row 90.
    commit(
        cx,
        &entity,
        vec![Op::Patch {
            id: id(LIST),
            props: PropsPatch {
                style: Patch::Set((sized(150.0, 100.0)).into()),
                ..PropsPatch::default()
            },
        }],
    )?;
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).renderer.row_work().rows.len()),
        32
    );
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).renderer.focus_state()),
        FocusState::shown(id(FIRST + 90))
    );
    assert!(painted(cx, &entity, id(FIRST + 90)).is_none());
    assert!(
        !ring_painted(cx),
        "a stale placeholder keeps no old focus ring"
    );
    assert!(!row_hit(cx, &entity, 90.5));
    while cx.update(gpui::Window::simulate_next_frame) != 0 {
        cx.run_until_parked();
    }
    assert!(painted(cx, &entity, id(FIRST + 90)).is_some());
    assert!(ring_painted(cx));
    Ok(())
}

/// Draws frames until none is requested, at most `limit`; returns how many were drawn.
fn frames_until_idle(cx: &mut gpui::VisualTestContext, limit: usize) -> usize {
    for drawn in 0..limit {
        if cx.update(gpui::Window::simulate_next_frame) == 0 {
            return drawn;
        }
        cx.run_until_parked();
    }
    limit
}

/// Focuses `target` before the next frame as Tab does, and draws that frame.
fn focus_now(cx: &mut gpui::VisualTestContext, entity: &gpui::Entity<Surface>, target: u64) {
    cx.update(|_, cx| {
        entity.update(cx, |surface, cx| {
            surface.renderer.budget_focus(surface.tree(cx), id(target));
            surface.renderer.focus_events();
            cx.notify();
        });
    });
    cx.run_until_parked();
}

fn reveal_state(cx: &mut gpui::VisualTestContext, entity: &gpui::Entity<Surface>) -> Reveal {
    cx.update(|_, cx| entity.read(cx).renderer.reveal_state())
}

fn focus_state(cx: &mut gpui::VisualTestContext, entity: &gpui::Entity<Surface>) -> FocusState {
    cx.update(|_, cx| entity.read(cx).renderer.focus_state())
}

#[::core::prelude::v1::test]
fn a_pending_reveal_without_a_cross_extent_stops_requesting_frames() -> TestResult {
    const INNER: u64 = 91_000;
    const INNER_ROW: u64 = 91_001;
    for nested in [false, true] {
        let mut app = TestAppContext::single();
        let mut window = TestWindow::open(&mut app);
        let (entity, cx) = (window.entity.clone(), &mut window.cx);
        let mut ops = tiny_measured_rows(100, 1.0)?;
        if nested {
            // An inner estimated list with no width inside an outer estimated row.
            for op in &mut ops {
                if let Op::Create {
                    id: node,
                    kind: Kind::View(props),
                } = op
                    && *node == id(FIRST + 50)
                {
                    props.style.height = None;
                }
            }
            ops.extend([
                view(
                    INNER,
                    Props {
                        list: Some(config(ListAxis::Vertical, 20.0, Some(0.0))?),
                        style: (sized(0.0, 30.0)).into(),
                        ..Props::default()
                    },
                ),
                append(FIRST + 50, INNER),
                view(
                    INNER_ROW,
                    Props {
                        focusable: true.into(),
                        style: (sized(10.0, 5.0)).into(),
                        ..Props::default()
                    },
                ),
                append(INNER, INNER_ROW),
            ]);
        }
        cx.update(|_, cx| {
            entity.update(cx, |surface, cx| -> TestResult {
                surface.apply(batch(ops), cx)?;
                surface.renderer.estimate_list(id(LIST), 1.0);
                if nested {
                    surface.renderer.estimate_list(id(INNER), 20.0);
                } else {
                    surface.apply(
                        batch(vec![Op::Patch {
                            id: id(LIST),
                            props: PropsPatch {
                                style: Patch::Set((sized(0.0, 100.0)).into()),
                                ..PropsPatch::default()
                            },
                        }]),
                        cx,
                    )?;
                }
                Ok(())
            })
        })?;
        cx.run_until_parked();
        frames_until_idle(cx, 8);
        let target = if nested { INNER_ROW } else { FIRST + 50 };
        focus_now(cx, &entity, target);
        // Without the cross-extent rule this requested a frame on every frame.
        assert!(frames_until_idle(cx, 64) <= 2, "nested {nested}");
        assert_eq!(cx.update(gpui::Window::simulate_next_frame), 0);
        assert_eq!(
            reveal_state(cx, &entity),
            Reveal::IDLE,
            "nested {nested}: an unreachable reveal is dropped, as for an empty viewport"
        );
        assert_eq!(
            focus_state(cx, &entity),
            FocusState::shown(id(target)),
            "nested {nested}: focus itself stays"
        );
        assert!(painted(cx, &entity, id(target)).is_none());
    }
    Ok(())
}

#[::core::prelude::v1::test]
fn rejected_and_admission_limited_reveal_targets_settle_and_stop() -> TestResult {
    const BAD: u64 = FIRST + 50;
    const FAR: u64 = FIRST + 20_000;
    // Rejected: two cap-height children make the row's intrinsic extent invalid.
    let mut app = TestAppContext::single();
    let mut window = TestWindow::open(&mut app);
    let (entity, cx) = (window.entity.clone(), &mut window.cx);
    let mut ops = tiny_measured_rows(100, 1.0)?;
    for op in &mut ops {
        if let Op::Create {
            id: node,
            kind: Kind::View(props),
        } = op
            && *node == id(BAD)
        {
            props.style.height = None;
        }
    }
    for child in [91_000, 91_001] {
        ops.extend([
            view(child, styled(sized(10.0, dekto_core::MAX_MAGNITUDE))),
            append(BAD, child),
        ]);
    }
    estimated_commit(cx, &entity, ops, 1.0)?;
    frames_until_idle(cx, 8);
    let measurements = cx.update(|_, cx| entity.read(cx).renderer.measurement_counters());
    focus_now(cx, &entity, BAD);
    // The rejected row keeps its validated signature, so it is placed at its kept
    // hint on the next frame instead of being remeasured: not a never-ready target.
    assert!(frames_until_idle(cx, 64) <= 2);
    assert_eq!(reveal_state(cx, &entity), Reveal::IDLE);
    let bounds = painted(cx, &entity, id(BAD)).ok_or("rejected row placed at its hint")?;
    assert_eq!(bounds.size.height, px(1.0));
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).renderer.measurement_counters())
            .list_measurements,
        measurements.list_measurements,
        "it was measured and rejected before the reveal and is not measured again"
    );

    // Admission: the first frame admits 512 dense rows; a reveal in a retry of that
    // frame finds the list's admission full, so it waits one fresh frame.
    let mut app = TestAppContext::single();
    let mut window = TestWindow::open(&mut app);
    let (entity, cx) = (window.entity.clone(), &mut window.cx);
    let mut ops = tiny_measured_rows(50_000, 1.0)?;
    if let Some(Op::Create {
        kind: Kind::View(props),
        ..
    }) = ops.first_mut()
    {
        props.list = Some(config(ListAxis::Vertical, 1.0, Some(1000.0))?);
    }
    estimated_commit(cx, &entity, ops, 1.0)?;
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).renderer.row_work().admitted),
        512
    );
    cx.update(|_, cx| {
        entity.update(cx, |surface, cx| {
            surface.renderer.budget_focus(surface.tree(cx), id(FAR));
            surface.renderer.queue_measurement_retry();
            surface.renderer.focus_events();
            cx.notify();
        });
    });
    cx.run_until_parked();
    assert_eq!(reveal_state(cx, &entity), Reveal::pending(id(FAR)));
    assert_eq!(cx.update(gpui::Window::simulate_next_frame), 1);
    cx.run_until_parked();
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).renderer.row_work().rows.first().copied()),
        Some(id(FAR)),
        "the fresh frame admits the destination first"
    );
    assert!(painted(cx, &entity, id(FAR)).is_some());
    assert!(
        frames_until_idle(cx, 64) < 64,
        "the dense window still settles"
    );
    assert_eq!(reveal_state(cx, &entity), Reveal::IDLE);
    Ok(())
}

/// A mount batch, its list identities outermost first, and the reveal target.
struct NestedLists {
    ops: Vec<Op>,
    lists: Vec<u64>,
    target: u64,
}

/// `depth` estimated lists nested through one auto-sized row each; the innermost
/// holds ten one-point focusable rows, the last of which is the target.
fn nested_lists(depth: u64) -> Result<NestedLists, Box<dyn Error>> {
    const LISTS: u64 = 100_000;
    const LEAVES: u64 = 120_000;
    let mut ops = Vec::new();
    let mut lists = Vec::new();
    let mut parent = 0;
    for level in 0..depth {
        // Identities are created in increasing order: list, then its row.
        let list = LISTS + 2 * level;
        let row = list + 1;
        lists.push(list);
        ops.extend([
            view(
                list,
                Props {
                    list: Some(config(ListAxis::Vertical, 20.0, Some(0.0))?),
                    style: (sized(200.0, 100.0)).into(),
                    ..Props::default()
                },
            ),
            append(parent, list),
        ]);
        if level + 1 < depth {
            ops.extend([view(row, Props::default()), append(list, row)]);
            parent = row;
        } else {
            for leaf in 0..10 {
                ops.extend([
                    view(
                        LEAVES + leaf,
                        Props {
                            focusable: true.into(),
                            style: (sized(10.0, 1.0)).into(),
                            ..Props::default()
                        },
                    ),
                    append(list, LEAVES + leaf),
                ]);
            }
        }
    }
    Ok(NestedLists {
        ops,
        lists,
        target: LEAVES + 9,
    })
}

#[::core::prelude::v1::test]
fn nested_pending_reveals_converge_within_the_shared_budget() -> TestResult {
    for depth in [2, 40] {
        let mut app = TestAppContext::single();
        let mut window = TestWindow::open(&mut app);
        let (entity, cx) = (window.entity.clone(), &mut window.cx);
        let NestedLists { ops, lists, target } = nested_lists(depth)?;
        cx.update(|_, cx| {
            entity.update(cx, |surface, cx| -> TestResult {
                surface.apply(batch(ops), cx)?;
                for &list in &lists {
                    surface.renderer.estimate_list(id(list), 50.0);
                }
                surface.renderer.budget_focus(surface.tree(cx), id(target));
                surface.renderer.focus_events();
                cx.notify();
                Ok(())
            })
        })?;
        cx.run_until_parked();
        let first = cx.update(|_, cx| entity.read(cx).renderer.row_work().rows);
        assert!(first.len() <= 32);
        // One row per level plus the target's: deeper than one frame's tokens stays
        // pending; two levels are ready in the first frame.
        let pending = depth > 31;
        assert_eq!(
            reveal_state(cx, &entity).pending.is_some(),
            pending,
            "depth {depth}"
        );
        let mut frames = 0;
        while cx.update(gpui::Window::simulate_next_frame) != 0 {
            cx.run_until_parked();
            frames += 1;
            assert!(cx.update(|_, cx| entity.read(cx).renderer.row_work().rows.len()) <= 32);
            assert!(frames < 16, "depth {depth}: continuations terminate");
        }
        assert_eq!(reveal_state(cx, &entity), Reveal::IDLE, "depth {depth}");
        assert!(painted(cx, &entity, id(target)).is_some(), "depth {depth}");
        assert_eq!(focus_state(cx, &entity), FocusState::shown(id(target)));
    }
    Ok(())
}

/// A fixed second list below the first.
const SECOND: u64 = 95_000;

/// `pending_reveal` with an empty fixed list `SECOND` below `LIST`.
fn pending_reveal_with_second_list(
    cx: &mut gpui::VisualTestContext,
    entity: &gpui::Entity<Surface>,
) -> TestResult {
    let mut ops = reveal_rows()?;
    ops.extend([
        view(
            SECOND,
            Props {
                list: Some(config(ListAxis::Vertical, 20.0, Some(0.0))?),
                style: (list_style()).into(),
                ..Props::default()
            },
        ),
        append(0, SECOND),
    ]);
    pending_reveal_after(cx, entity, ops)
}

#[::core::prelude::v1::test]
fn commits_during_a_pending_reveal_keep_or_drop_it_as_the_focus_model_says() -> TestResult {
    for edit in [
        "insert above",
        "delete above",
        "hide target",
        "remove target",
        "move to another list",
        "remove list mode",
    ] {
        let mut app = TestAppContext::single();
        let mut window = TestWindow::open(&mut app);
        let (entity, cx) = (window.entity.clone(), &mut window.cx);
        pending_reveal_with_second_list(cx, &entity)?;
        let ops = match edit {
            "insert above" => insert_rows(96_000, 40, FIRST + 10),
            "delete above" => (FIRST + 10..FIRST + 60).map(remove).collect(),
            "hide target" => vec![hide(TARGET, true)],
            "remove target" => vec![remove(TARGET)],
            "move to another list" => vec![remove(TARGET), append(SECOND, TARGET)],
            _ => vec![Op::Patch {
                id: id(LIST),
                props: PropsPatch {
                    list: boxed_list_patch(Patch::Reset),
                    ..PropsPatch::default()
                },
            }],
        };
        commit(cx, &entity, ops)?;
        assert!(frames_until_idle(cx, 32) < 32, "{edit}: continuations stop");
        assert_eq!(reveal_state(cx, &entity), Reveal::IDLE, "{edit}");
        let kept = !matches!(edit, "hide target" | "remove target");
        assert_eq!(
            focus_state(cx, &entity),
            if kept {
                FocusState::shown(id(TARGET))
            } else {
                FocusState::default()
            },
            "{edit}"
        );
        let bounds = painted(cx, &entity, id(TARGET));
        match edit {
            "insert above" | "delete above" => {
                let bounds = bounds.ok_or("revealed after the commit")?;
                assert!(
                    bounds.top() >= px(0.0) && bounds.bottom() <= px(100.0),
                    "{edit}"
                );
            }
            "move to another list" => {
                let bounds = bounds.ok_or("revealed in the second list")?;
                assert!(bounds.top() >= px(100.0) && bounds.bottom() <= px(200.0));
            }
            "remove list mode" => assert!(bounds.is_some(), "an ordinary child lays out"),
            _ => assert!(bounds.is_none(), "{edit}"),
        }
    }
    Ok(())
}

/// The first painted row of `rows` that straddles the viewport top, with its top.
fn leading_row(
    cx: &mut gpui::VisualTestContext,
    entity: &gpui::Entity<Surface>,
    rows: impl Iterator<Item = u64>,
) -> Option<(u64, f32)> {
    rows.filter_map(|row| painted(cx, entity, id(row)).map(|bounds| (row, bounds)))
        .find(|(_, bounds)| bounds.top() <= px(0.0) && bounds.bottom() > px(0.0))
        .map(|(row, bounds)| (row, f32::from(bounds.top())))
}

#[::core::prelude::v1::test]
fn a_commit_during_a_held_reveal_restores_the_leading_anchor_and_ends_the_hold() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = TestWindow::open(&mut app);
    let (entity, cx) = (window.entity.clone(), &mut window.cx);
    pending_reveal(cx, &entity)?;
    assert_eq!(cx.update(gpui::Window::simulate_next_frame), 1);
    cx.run_until_parked();
    assert_eq!(reveal_state(cx, &entity), Reveal::held(id(TARGET)));
    assert_eq!(top(cx, &entity, TARGET), Some(60.0));
    // Unmeasured rows inserted between the leading row and the held row, and a
    // deletion far above.
    let mut ops = insert_rows(96_000, 30, TARGET - 5);
    ops.push(remove(FIRST + 1));
    commit(cx, &entity, ops)?;
    assert_eq!(
        reveal_state(cx, &entity),
        Reveal::IDLE,
        "the commit's keyed anchor supersedes the hold"
    );
    let (leading, screen) =
        leading_row(cx, &entity, FIRST + 300..TARGET).ok_or("a leading row is painted")?;
    // Without the rule the held row stayed put while the visible rows above it slid
    // down by every correction (59, 81, 99 for one of them).
    for _ in 0..32 {
        if cx.update(gpui::Window::simulate_next_frame) == 0 {
            break;
        }
        cx.run_until_parked();
        assert_eq!(top(cx, &entity, leading), Some(screen), "row {leading}");
    }
    assert_eq!(cx.update(gpui::Window::simulate_next_frame), 0);
    assert_eq!(top(cx, &entity, leading), Some(screen));
    Ok(())
}

/// One navigation input, delivered to the renderer without drawing a frame.
#[derive(Clone, Copy, Debug)]
enum Navigation {
    Wheel,
    Tab,
    ScrollIntoView,
    Press,
}

/// Delivers `inputs` in order inside one update, so no frame runs between them, and
/// schedules the next frame.
fn navigate(
    cx: &mut gpui::VisualTestContext,
    entity: &gpui::Entity<Surface>,
    inputs: &[Navigation],
) {
    use crate::retained::a11y::AccessibilityAction;
    cx.update(|_, cx| {
        entity.update(cx, |surface, cx| {
            for &input in inputs {
                match input {
                    Navigation::Wheel => assert!(
                        surface
                            .renderer
                            .scroll(point(px(50.0), px(50.0)), point(px(0.0), px(800.0)))
                    ),
                    Navigation::Tab => {
                        surface.lease(cx, |renderer, core, _| {
                            renderer.key(
                                &mut core.tree,
                                "tab",
                                dekto_core::Modifiers::default(),
                                true,
                                false,
                            )
                        });
                    }
                    Navigation::ScrollIntoView => {
                        assert!(surface.lease(cx, |renderer, core, _| {
                            renderer.accessibility_action(
                                &mut core.tree,
                                id(FIRST + 10),
                                AccessibilityAction::ScrollIntoView,
                            )
                        }));
                    }
                    Navigation::Press => {
                        // The placeholder takes no press; pressing nothing clears focus.
                        let position = point(px(50.0), px(99.0));
                        surface.renderer.press(surface.tree(cx), position);
                        assert!(surface.renderer.pressed().is_empty());
                        surface.renderer.release(surface.tree(cx), position, true);
                    }
                }
            }
            surface.renderer.focus_events();
            cx.notify();
        });
    });
}

#[::core::prelude::v1::test]
fn navigation_between_two_frames_resolves_in_arrival_order() -> TestResult {
    use Navigation::{Press, ScrollIntoView, Tab, Wheel};
    for inputs in [
        [Wheel, Tab],
        [Tab, Wheel],
        [ScrollIntoView, Press],
        [Press, ScrollIntoView],
    ] {
        let mut app = TestAppContext::single();
        let mut window = TestWindow::open(&mut app);
        let (entity, cx) = (window.entity.clone(), &mut window.cx);
        pending_reveal(cx, &entity)?;
        navigate(cx, &entity, &inputs);
        cx.run_until_parked();
        assert!(frames_until_idle(cx, 32) < 32);
        assert_eq!(reveal_state(cx, &entity), Reveal::IDLE, "{inputs:?}");
        match inputs {
            [Wheel, Tab] => {
                assert_eq!(focus_state(cx, &entity), FocusState::shown(id(TARGET + 1)));
                assert!(
                    painted(cx, &entity, id(TARGET + 1)).is_some(),
                    "the later Tab wins"
                );
            }
            [Tab, Wheel] => {
                assert_eq!(focus_state(cx, &entity), FocusState::shown(id(TARGET + 1)));
                assert!(
                    painted(cx, &entity, id(TARGET + 1)).is_none(),
                    "the later wheel wins"
                );
                assert!(anchored_offset(cx, &entity) < 200.0);
            }
            [ScrollIntoView, Press] => {
                assert_eq!(focus_state(cx, &entity), FocusState::shown(id(TARGET)));
                assert!(
                    painted(cx, &entity, id(FIRST + 10)).is_none(),
                    "the later press wins"
                );
            }
            _ => {
                assert_eq!(focus_state(cx, &entity), FocusState::shown(id(TARGET)));
                assert_eq!(
                    top(cx, &entity, FIRST + 10),
                    Some(0.0),
                    "the later action wins"
                );
            }
        }
    }
    Ok(())
}

#[::core::prelude::v1::test]
fn a_wheel_that_moves_nothing_at_a_boundary_keeps_the_pending_reveal() -> TestResult {
    // Decision: only input that moves an offset is newer navigation. A wheel past the
    // end moves nothing the user can see, so the pending reveal still completes.
    const LAST: u64 = FIRST + 999;
    let mut app = TestAppContext::single();
    let mut window = TestWindow::open(&mut app);
    let (entity, cx) = (window.entity.clone(), &mut window.cx);
    estimated_commit(cx, &entity, reveal_rows()?, 2.0)?;
    cx.update(|_, cx| {
        entity.update(cx, |surface, cx| {
            surface.renderer.budget_focus(surface.tree(cx), id(LAST));
            surface.renderer.queue_measurement_retry();
            surface.renderer.focus_events();
            cx.notify();
        });
    });
    cx.run_until_parked();
    assert_eq!(reveal_state(cx, &entity), Reveal::pending(id(LAST)));
    let moved = cx.update(|_, cx| {
        entity.update(cx, |surface, _| {
            surface
                .renderer
                .scroll(point(px(50.0), px(50.0)), point(px(0.0), px(-50.0)))
        })
    });
    assert!(!moved, "the list is already at its end");
    assert_eq!(reveal_state(cx, &entity), Reveal::pending(id(LAST)));
    cx.run_until_parked();
    frames_until_idle(cx, 32);
    let bounds = painted(cx, &entity, id(LAST)).ok_or("revealed at the end")?;
    assert_eq!(bounds.bottom(), px(100.0));
    assert_eq!(reveal_state(cx, &entity), Reveal::IDLE);
    Ok(())
}

#[::core::prelude::v1::test]
fn a_pending_focus_placeholder_is_published_at_its_estimated_geometry() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = TestWindow::open(&mut app);
    let (entity, cx) = (window.entity.clone(), &mut window.cx);
    pending_reveal(cx, &entity)?;
    assert!(painted(cx, &entity, id(TARGET)).is_none());
    let node = cx.update(|window, cx| {
        let surface = entity.read(cx);
        let viewport = Bounds {
            origin: point(px(0.0), px(0.0)),
            size: window.viewport_size(),
        };
        surface
            .renderer
            .accessibility_node(surface.tree(cx), id(TARGET), viewport, 2.0)
    });
    let node = node.ok_or("the focused placeholder row is published")?;
    // Offset 870 and an estimated 968..970: the viewport's last two points.
    assert_eq!(
        node.bounds(),
        Some(gpui::accesskit::Rect::new(0.0, 196.0, 400.0, 200.0))
    );
    Ok(())
}

#[::core::prelude::v1::test]
fn horizontal_start_aligned_reveals_include_gap_and_padding() -> TestResult {
    const PADDING: f64 = 7.0;
    const GAP: f64 = 3.0;
    let mut app = TestAppContext::single();
    let mut window = TestWindow::open(&mut app);
    let (entity, cx) = (window.entity.clone(), &mut window.cx);
    let mut ops = rows(100, ListAxis::Horizontal, Some(0.0))?;
    for op in &mut ops {
        if let Op::Create {
            id: node,
            kind: Kind::View(props),
        } = op
        {
            if *node == id(LIST) {
                props.style.padding = Some([NonNegative::new(PADDING)?; 4].into());
                props.style.gap = Some(NonNegative::new(GAP)?);
            } else {
                props.style.width = Some(points(if *node == id(FIRST + 50) { 40.0 } else { 2.0 }));
            }
        }
    }
    estimated_commit(cx, &entity, ops, 10.0)?;
    settle(cx);
    let left = |cx: &mut gpui::VisualTestContext, row: u64| {
        painted(cx, &entity, id(row))
            .map(|bounds| (f32::from(bounds.left()), f32::from(bounds.right())))
    };
    // End-aligned: row 50 starts after 50 rows of 2 and 50 gaps of 3 past the padding.
    focus_now(cx, &entity, FIRST + 50);
    settle(cx);
    assert_eq!(left(cx, FIRST + 50), Some((160.0, 200.0)));
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).renderer.logical_scroll_offset(id(LIST)))
            .map(|offset| offset.x),
        Some(PADDING + 50.0 * 5.0 + 40.0 - 200.0)
    );
    // Wheel past it, make every row stale, then reveal it from the far side in a
    // retry: it is pending first and then start-aligned at the viewport's start.
    wheel(cx, 400.0, true);
    settle(cx);
    commit(
        cx,
        &entity,
        vec![Op::Patch {
            id: id(LIST),
            props: PropsPatch {
                style: Patch::Set(
                    (Style {
                        width: Some(points(200.0)),
                        height: Some(points(90.0)),
                        padding: Some([NonNegative::new(PADDING)?; 4].into()),
                        gap: Some(NonNegative::new(GAP)?),
                        ..Style::default()
                    })
                    .into(),
                ),
                ..PropsPatch::default()
            },
        }],
    )?;
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).renderer.row_work().rows.len()),
        32
    );
    cx.update(|_, cx| {
        entity.update(cx, |surface, cx| {
            surface
                .renderer
                .budget_focus(surface.tree(cx), id(FIRST + 50));
            surface.renderer.queue_measurement_retry();
            surface.renderer.focus_events();
            cx.notify();
        });
    });
    cx.run_until_parked();
    assert_eq!(reveal_state(cx, &entity), Reveal::pending(id(FIRST + 50)));
    settle(cx);
    assert_eq!(reveal_state(cx, &entity), Reveal::IDLE);
    assert_eq!(left(cx, FIRST + 50), Some((0.0, 40.0)));
    assert_eq!(left(cx, FIRST + 51), Some((43.0, 45.0)), "one gap after it");
    Ok(())
}

#[::core::prelude::v1::test]
fn lb14t_wheel_on_unrelated_scroll_view_cancels_pending_list_reveal() -> TestResult {
    const SCROLLER: u64 = 100_000;
    let mut app = TestAppContext::single();
    let mut window = TestWindow::open(&mut app);
    let (entity, cx) = (window.entity.clone(), &mut window.cx);
    let mut ops = reveal_rows()?;
    ops.extend([
        view(
            SCROLLER,
            Props {
                scroll: dekto_core::Scroll::Vertical,
                style: (sized(200.0, 100.0)).into(),
                ..Props::default()
            },
        ),
        view(
            SCROLLER + 1,
            styled(Style {
                shrink: Some(NonNegative::new(0.0)?),
                ..sized(200.0, 500.0)
            }),
        ),
        append(SCROLLER, SCROLLER + 1),
        append(0, SCROLLER),
    ]);
    pending_reveal_after(cx, &entity, ops)?;
    let before = anchored_offset(cx, &entity);
    let viewport = painted(cx, &entity, id(SCROLLER)).ok_or("unrelated viewport missing")?;
    cx.simulate_event(gpui::ScrollEvent {
        position: viewport.origin + point(px(50.0), px(50.0)),
        delta: gpui::ScrollDelta::Pixels(point(px(0.0), px(-25.0))),
        ..Default::default()
    });
    assert_eq!(reveal_state(cx, &entity), Reveal::IDLE);
    assert_offset(cx, &entity, before);
    let offset = cx
        .update(|_, cx| entity.read(cx).renderer.logical_scroll_offset(id(SCROLLER)))
        .ok_or("unrelated scroll state missing")?;
    assert_eq!(offset.y.to_bits(), 25.0_f64.to_bits());
    assert!(frames_until_idle(cx, 32) < 32);
    assert_eq!(reveal_state(cx, &entity), Reveal::IDLE);
    assert_eq!(focus_state(cx, &entity), FocusState::shown(id(TARGET)));
    Ok(())
}
