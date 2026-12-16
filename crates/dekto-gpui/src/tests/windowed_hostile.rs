//! Mode resets from hostile batches must rebuild a previously rendered logical index.
use super::{fixtures::*, *};
use dekto_core::{
    ItemExtent, ListAxis, ListConfig, ListExtent, ListRowsRequest, ListRun, ListSplice,
};
use dekto_core::{Patch, PropsPatch};

const LIST: u64 = 65_536;
const ROW: u64 = 65_537;

fn config(windowed: bool, stick_to_end: bool) -> Result<ListConfig, dekto_core::ValueError> {
    Ok(ListConfig {
        outline: false,
        reorder: false,
        selection: None,
        row_metadata: dekto_core::ListMetadata::default(),
        axis: ListAxis::Vertical,
        extent: ListExtent::Fixed(ItemExtent::new(10.0)?),
        overscan: None,
        windowed,
        stick_to_end,
    })
}

fn mode(windowed: bool, sticks: bool) -> Result<Op, dekto_core::ValueError> {
    Ok(Op::Patch {
        id: id(LIST),
        props: PropsPatch {
            list: Some(Box::new(Patch::Set(config(windowed, sticks)?))),
            ..Default::default()
        },
    })
}

fn declaration(
    count: u32,
    revision: u64,
    row: u32,
    insert: u32,
) -> Result<Op, dekto_core::ValueError> {
    Ok(Op::ListRows(Box::new(ListRowsRequest::new(
        id(LIST),
        revision,
        count,
        Box::new([ListRun {
            start: row,
            count: 1,
        }]),
        Box::new([ListSplice {
            at: 0,
            remove: 0,
            insert,
        }]),
    )?)))
}

#[::core::prelude::v1::test]
fn hostile_reset_batches_rebuild_from_the_final_declaration() -> TestResult {
    for (declaration_before_reset, sticks) in
        [(false, false), (true, false), (false, true), (true, true)]
    {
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
                        list: Some(Box::new(config(true, sticks)?)),
                        style: Style {
                            width: Some(points(200.0)),
                            height: Some(points(100.0)),
                            ..Default::default()
                        }
                        .into(),
                        ..Default::default()
                    },
                ),
                append(0, LIST),
                view(ROW, Props::default()),
                append(LIST, ROW),
                declaration(1000, 1, 0, 1000)?,
            ],
        )?;
        // JS mounted the first row, which is not in view of a list that opens at its end.
        assert_eq!(painted(cx, &entity, id(ROW)).is_none(), sticks);
        wheel(cx, 200.0);
        let ops = if declaration_before_reset {
            vec![
                declaration(1005, 2, 0, 5)?,
                mode(false, sticks)?,
                mode(true, sticks)?,
                Op::Remove {
                    parent: id(LIST),
                    child: id(ROW),
                },
            ]
        } else {
            vec![
                mode(false, sticks)?,
                mode(true, sticks)?,
                declaration(17, 1, 6, 17)?,
            ]
        };
        // Production apply plus a headless frame must not use stale row keys/counts.
        commit(cx, &entity, ops)?;
        let offset = cx.update(|_, cx| entity.read(cx).renderer.scroll_offset(id(LIST)));
        // One that was let go of follows its end again, as a new list does.
        let start = if sticks && !declaration_before_reset {
            70.0
        } else {
            0.0
        };
        assert_eq!(offset.map(|offset| offset.y), Some(px(start)));
        if declaration_before_reset {
            assert!(painted(cx, &entity, id(ROW)).is_none());
        } else {
            assert_eq!(
                painted(cx, &entity, id(ROW))
                    .ok_or("new row not painted")?
                    .top(),
                px(60.0 - start)
            );
        }
        wheel(cx, 10_000.0);
        let offset = cx.update(|_, cx| entity.read(cx).renderer.scroll_offset(id(LIST)));
        assert_eq!(
            offset.map(|offset| offset.y),
            Some(px(if declaration_before_reset { 0.0 } else { 70.0 }))
        );
    }
    Ok(())
}

mod pinned_ranges {
    use super::*;
    use crate::headless::Headless;
    use dekto_core::{ListMetadata, ListRange, ListRowKind, ListRowMetadata};
    use std::collections::BTreeSet;

    const COUNT: u32 = 10_000;

    fn apply(window: &mut Headless, ops: Vec<Op>) -> TestResult {
        window.handle().submit(batch(ops))?;
        window.apply_next()?;
        Ok(())
    }

    fn ranges(window: &mut Headless) -> Vec<ListRange> {
        window
            .take_events()
            .into_iter()
            .filter_map(|event| match event.kind {
                EventKind::ListRange(range) => Some(range),
                _ => None,
            })
            .collect()
    }

    fn window(sectioned: bool, focus: bool) -> Result<Headless, Box<dyn Error>> {
        let mut window = Headless::new()?;
        let mut declaration = config(true, false)?;
        declaration.overscan = Some(dekto_core::Overscan::new(0.0)?);
        if sectioned {
            declaration.row_metadata = ListMetadata::new(&[
                ListRowMetadata::new(0, ListRowKind::Header, true)?,
                ListRowMetadata::new(5_000, ListRowKind::Header, true)?,
            ])?;
        }
        apply(
            &mut window,
            vec![
                view(
                    LIST,
                    Props {
                        list: Some(Box::new(declaration)),
                        style: sized(200.0, 100.0).into(),
                        ..Default::default()
                    },
                ),
                append(0, LIST),
                view(
                    ROW,
                    Props {
                        focusable: focus.into(),
                        ..Default::default()
                    },
                ),
                append(LIST, ROW),
                super::declaration(COUNT, 1, 0, COUNT)?,
            ],
        )?;
        if focus {
            window.focus_steps(1, false);
        }
        Ok(window)
    }

    fn answer(
        window: &mut Headless,
        mounted: &mut BTreeSet<u32>,
        runs: &[ListRun],
        focus: bool,
    ) -> TestResult {
        let next: BTreeSet<_> = runs
            .iter()
            .flat_map(|run| run.start..run.start + run.count)
            .collect();
        let mut ops = Vec::new();
        for row in mounted.iter() {
            let child = id(ROW + u64::from(*row));
            ops.push(Op::Remove {
                parent: id(LIST),
                child,
            });
            if !next.contains(row) {
                ops.push(Op::Destroy { id: child });
            }
        }
        // Reattach retained children in final logical order in the same atomic batch.
        for row in &next {
            let child = ROW + u64::from(*row);
            if !mounted.contains(row) {
                ops.push(view(
                    child,
                    Props {
                        focusable: (focus && *row == 0).into(),
                        ..Default::default()
                    },
                ));
            }
            ops.push(append(LIST, child));
        }
        ops.push(Op::ListRows(Box::new(ListRowsRequest::new(
            id(LIST),
            1,
            COUNT,
            runs.into(),
            Box::default(),
        )?)));
        apply(window, ops)?;
        *mounted = next;
        Ok(())
    }

    fn answer_range(
        window: &mut Headless,
        mounted: &mut BTreeSet<u32>,
        range: ListRange,
        sectioned: bool,
        focus: bool,
    ) -> TestResult {
        let mut pins = BTreeSet::new();
        if sectioned {
            pins.insert(if range.start() < 5_000 { 0 } else { 5_000 });
        }
        pins.extend(range.focus());
        let mut runs: Vec<_> = pins
            .into_iter()
            .filter(|row| *row < range.start() || *row >= range.end())
            .map(|start| ListRun { start, count: 1 })
            .collect();
        runs.push(ListRun {
            start: range.start(),
            count: range.end() - range.start(),
        });
        runs.sort_by_key(|run| run.start);
        answer(window, mounted, &runs, focus)
    }

    fn scroll_section(sectioned: bool, focus: bool) -> Result<usize, Box<dyn Error>> {
        let mut window = window(sectioned, focus)?;
        let mut mounted = BTreeSet::from([0]);
        let mut posts = 0;
        for step in 0..500 {
            if step != 0 {
                window.scroll_at((50.0, 50.0), 0.0, -100.0);
            }
            let requests = ranges(&mut window);
            assert!(requests.len() <= 1);
            for range in requests {
                // Every post is justified by exhausted forward coverage, never a pin.
                if step != 0 {
                    let coverage_end = step * 10 + 25;
                    assert!(
                        !mounted.contains(&(coverage_end - 1)),
                        "unnecessary request at {step}"
                    );
                }
                assert_eq!(
                    range.focus(),
                    focus.then_some(0).filter(|row| *row < range.start())
                );
                posts += 1;
                answer_range(&mut window, &mut mounted, range, sectioned, focus)?;
                assert!(ranges(&mut window).is_empty());
            }
        }
        Ok(posts)
    }

    #[::core::prelude::v1::test]
    fn sticky_pin_requests_match_unsectioned_coverage_for_five_thousand_rows() -> TestResult {
        let ordinary = scroll_section(false, false)?;
        let sticky = scroll_section(true, false)?;
        eprintln!("SEC-5b 5,000-row section: ordinary={ordinary}, sticky={sticky}");
        assert_eq!(sticky, ordinary);
        Ok(())
    }

    #[::core::prelude::v1::test]
    fn distant_focus_pin_requests_match_unfocused_coverage() -> TestResult {
        let ordinary = scroll_section(false, false)?;
        let focused = scroll_section(false, true)?;
        eprintln!("SEC-5b 5,000-row scroll: ordinary={ordinary}, focused={focused}");
        assert_eq!(focused, ordinary);
        Ok(())
    }

    #[::core::prelude::v1::test]
    fn crossing_section_trims_stale_header_once_despite_complete_coverage() -> TestResult {
        let mut window = window(true, false)?;
        ranges(&mut window);
        let mut mounted = BTreeSet::from([0]);
        window.scroll_at((50.0, 50.0), 0.0, -49_900.0);
        let posted = ranges(&mut window);
        assert_eq!(posted.len(), 1);
        assert_eq!((posted[0].start(), posted[0].end()), (4_975, 5_030));
        answer_range(&mut window, &mut mounted, posted[0], true, false)?;
        assert!(mounted.contains(&0), "the header of the first row in view");
        assert!(
            ranges(&mut window).is_empty(),
            "current header remains pinned"
        );
        // Rows 5,001 to 5,026 are what it needs now, and they are there.
        window.scroll_at((50.0, 50.0), 0.0, -110.0);
        assert_eq!(ranges(&mut window).len(), 1, "stale header must be trimmed");
        for _ in 0..3 {
            window.render_pass();
        }
        assert!(
            ranges(&mut window).is_empty(),
            "identical request must not repeat"
        );
        Ok(())
    }

    #[::core::prelude::v1::test]
    fn far_singleton_without_pin_ownership_still_trims() -> TestResult {
        let mut window = window(true, false)?;
        ranges(&mut window);
        let mut mounted = BTreeSet::from([0]);
        answer(
            &mut window,
            &mut mounted,
            &[
                ListRun { start: 0, count: 1 },
                ListRun {
                    start: 100,
                    count: 1,
                },
                ListRun {
                    start: 985,
                    count: 55,
                },
            ],
            false,
        )?;
        ranges(&mut window);
        window.scroll_at((50.0, 50.0), 0.0, -10_000.0);
        assert_eq!(ranges(&mut window).len(), 1);
        Ok(())
    }
}
