//! `-- --list-only`, also part of the default run, mounts 5,000 and 20,000 fixed rows
//! as a flow `ScrollView` list (`scroll_list`) and as a native List (`list`), and times
//! the first mount, an unchanged frame, a one-point scroll, a scroll that changes the
//! mounted window, text updates inside and outside that window, a middle insert and
//! remove, and a hidden toggle, each as one drawn frame. Fails when a step draws other
//! than one frame or no paragraph in the window is painted.

use crate::bench::{Result, print_row};
use crate::existing::COUNTS;
use crate::frames::{MOUNT_WARMUP, WINDOWS, frame, input_frame};
use std::time::{Duration, Instant};
use tansy_gpui::{headless::Headless, shapes};

fn mount_list(window: &mut Headless, list: &shapes::ScrollList) -> Result<Duration> {
    let mut mount = Duration::ZERO;
    for batch in &list.batches {
        window.handle().submit(batch.clone())?;
        let start = Instant::now();
        window.apply_next()?;
        mount += start.elapsed();
    }
    Ok(mount)
}

pub(crate) fn visible_list_text(
    window: &mut Headless,
    list: &shapes::ScrollList,
) -> Result<tansy_core::NodeId> {
    for index in 0..list.rows.len() {
        if window
            .painted_bounds(shapes::node(3 + index * 3)?)
            .is_some()
        {
            return Ok(shapes::node(4 + index * 3)?);
        }
    }
    Err("text update requires a painted paragraph".into())
}

pub(crate) fn report_lists() -> Result<()> {
    use std::collections::BTreeMap;
    use tansy_core::{Batch, Kind, Op, PROTOCOL_VERSION, Patch, Props, PropsPatch};
    for rows in COUNTS {
        for native in [false, true] {
            let mut samples: BTreeMap<&str, Vec<Duration>> = BTreeMap::new();
            for sample in 0..WINDOWS {
                let mut window = Headless::new()?;
                let list = if native {
                    shapes::list(rows, window.root(), 0)?
                } else {
                    shapes::scroll_list(rows, window.root(), 0)?
                };
                let mount = mount_list(&mut window, &list)?;
                let mut record = |metric, elapsed| {
                    if sample >= MOUNT_WARMUP {
                        samples.entry(metric).or_default().push(elapsed);
                    }
                };
                record("first_mount", mount);
                record("no_change_frame", window.render_pass());
                let middle = f32::from(u16::try_from(rows / 2)?) * 25.0;
                window.scroll_node(list.viewport, 0.0, -middle - 7.0);
                record(
                    "scroll_frame",
                    input_frame(&mut window, |window| {
                        window.scroll_node(list.viewport, 0.0, -1.0);
                    })?,
                );
                record(
                    "window_change_frame",
                    input_frame(&mut window, |window| {
                        window.scroll_node(list.viewport, 0.0, -2_800.0);
                    })?,
                );
                let in_window = visible_list_text(&mut window, &list)?;
                let off_window = shapes::node(4)?;
                for (metric, target) in [
                    ("text_update_in_window", in_window),
                    ("text_update_off_window", off_window),
                ] {
                    window
                        .handle()
                        .submit(shapes::relabel(target, "New row content"))?;
                    record(metric, frame(&mut window)?);
                }
                let inserted = shapes::node(3 * rows + 10)?;
                let before = *list.rows.get(rows / 2).ok_or("middle row missing")?;
                let mut commit = |metric, ops| -> Result<()> {
                    window.handle().submit(Batch {
                        version: PROTOCOL_VERSION,
                        ops,
                    })?;
                    record(metric, frame(&mut window)?);
                    Ok(())
                };
                commit(
                    "middle_insert",
                    vec![
                        Op::Create {
                            id: inserted,
                            kind: Kind::View(Props::default()),
                        },
                        Op::Insert {
                            parent: list.content,
                            child: inserted,
                            before,
                        },
                    ],
                )?;
                commit(
                    "middle_remove",
                    vec![
                        Op::Remove {
                            parent: list.content,
                            child: inserted,
                        },
                        Op::Destroy { id: inserted },
                    ],
                )?;
                commit(
                    "hidden_toggle",
                    vec![Op::Patch {
                        id: before,
                        props: PropsPatch {
                            hidden: Patch::Set(true),
                            ..PropsPatch::default()
                        },
                    }],
                )?;
            }
            report_list_samples(rows, native, samples)?;
        }
    }
    Ok(())
}

fn report_list_samples(
    rows: usize,
    native: bool,
    samples: std::collections::BTreeMap<&str, Vec<Duration>>,
) -> Result<()> {
    for (metric, mut values) in samples {
        print_row(
            format_args!(
                "test,{rows},{},distinct,{metric}",
                if native { "list" } else { "scroll_list" }
            ),
            3,
            &mut values,
        )?;
    }
    Ok(())
}
