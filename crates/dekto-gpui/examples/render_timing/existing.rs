//! Text updates come in two kinds: one that changes the label's width but not its line
//! count, and one that adds or removes a wrapped line, which moves every later sibling
//! and, in the `app` shape, every child of a 1,392-child ancestor of the label.
//!
//! `scroll_frame` times one trackpad wheel event over a window-filling scroll list, from
//! input dispatch to the drawn frame, alternating 37pt down and up around the middle of
//! the list; the harness checks that each event drew exactly one frame. For the
//! `scroll_list` shape the `nodes` column counts rows, three nodes each.
//!
//! The `hover_list` shape is the same list with a paint-only hover background and
//! pressed background on every row. `hover_frame` times one pointer move from one row to
//! the next, from input dispatch to the drawn frame; `press_frame` times a press-down
//! or a release on the hovered row; `hover_scroll_frame` times the wheel events of
//! `scroll_frame` with the pointer resting over the list, so each also moves hover to
//! the row now under the pointer. The harness checks each input drew exactly one frame.
//! The `focus_siblings` rows isolate a native Tab transition or focus-visible style
//! change and exactly one drawn frame, excluding GPUI key dispatch. Behavior tests
//! exercise actual platform key dispatch separately.
//! `focus_siblings` is unculled, so every paint-only frame visits all N siblings; Tab restyles two nodes.

use crate::bench::{Result, print_row};
use crate::frames::{MOUNT_WARMUP, UPDATE_WARMUP, UPDATES, WINDOWS, frame, input_frame, scaled};
use crate::lists::report_lists;
use dekto_gpui::{
    headless::Headless,
    shapes::{self, Labels, RowOverlays, Shape},
};
use std::time::{Duration, Instant};

/// Node counts of the default run's shapes and row counts of its lists. The smaller
/// test counts still overflow the viewport, so Tab, scroll and hover leave it and the
/// lists' 2,800pt window change stays inside the content.
pub(crate) const COUNTS: [usize; 2] = scaled([5_000, 20_000], [500, 2_000]);

#[derive(Default)]
struct Samples {
    mount: Vec<Duration>,
    recolour: Vec<Duration>,
    widen: Vec<Duration>,
    relabel: Vec<Duration>,
    unchanged: Vec<Duration>,
}

fn measure(shape: Shape, count: usize, labels: Labels, platform_text: bool) -> Result<Samples> {
    let mut samples = Samples::default();
    for sample in 0..WINDOWS {
        let mut window = if platform_text {
            Headless::with_platform_text()?
        } else {
            Headless::new()?
        };
        let mounted = shapes::mount_labelled(shape, count, window.root(), labels)?;
        window.handle().submit(mounted.batch.clone())?;
        let mount = frame(&mut window)?;
        if sample >= MOUNT_WARMUP {
            samples.mount.push(mount);
        }
        for update in 0..UPDATES {
            let keep = update >= UPDATE_WARMUP;
            window
                .handle()
                .submit(shapes::recolour(&mounted, u8::try_from(update)?))?;
            let recolour = frame(&mut window)?;
            let mut text = |text| -> Result<Duration> {
                window
                    .handle()
                    .submit(shapes::relabel(mounted.label, text))?;
                frame(&mut window)
            };
            let widen = [text(shapes::WIDER_LABEL)?, text(shapes::SHORT_LABEL)?];
            let relabel = [text(shapes::LONG_LABEL)?, text(shapes::SHORT_LABEL)?];
            let unchanged = window.render_pass();
            if keep {
                samples.recolour.push(recolour);
                samples.widen.extend(widen);
                samples.relabel.extend(relabel);
                samples.unchanged.push(unchanged);
            }
        }
    }
    Ok(samples)
}

/// Scroll frames over a list of `rows` rows.
fn measure_scroll(rows: usize) -> Result<Vec<Duration>> {
    let mut samples = Vec::new();
    for sample in 0..WINDOWS {
        let mut window = Headless::new()?;
        let list = shapes::scroll_list(rows, window.root(), 0)?;
        for batch in list.batches {
            window.handle().submit(batch)?;
            window.apply_next()?;
        }
        // Start in the middle so both directions move.
        let middle = f32::from(u16::try_from(rows / 2)?) * 20.0;
        if !window.scroll_node(list.viewport, 0.0, -middle) {
            return Err("scroll list was not painted".into());
        }
        for update in 0..2 * UPDATES {
            let delta = if update.is_multiple_of(2) {
                -37.0
            } else {
                37.0
            };
            let before = window.frames();
            let start = Instant::now();
            window.scroll_node(list.viewport, 0.0, delta);
            let elapsed = start.elapsed();
            if window.frames() != before + 1 {
                return Err("a scroll event must draw exactly one frame".into());
            }
            if sample >= MOUNT_WARMUP && update >= 2 * UPDATE_WARMUP {
                samples.push(elapsed);
            }
        }
    }
    Ok(samples)
}

/// Hover, press and hover-while-scrolling frames over a hoverable list of `rows` rows.
#[derive(Default)]
struct HoverSamples {
    hover: Vec<Duration>,
    press: Vec<Duration>,
    scroll: Vec<Duration>,
}

fn measure_hover(rows: usize) -> Result<HoverSamples> {
    let mut samples = HoverSamples::default();
    for sample in 0..WINDOWS {
        let mut window = Headless::new()?;
        let list = shapes::hover_list(rows, window.root(), 0, &RowOverlays::paint_only())?;
        for batch in list.batches {
            window.handle().submit(batch)?;
            window.apply_next()?;
        }
        let middle = f32::from(u16::try_from(rows / 2)?) * 20.0;
        if !window.scroll_node(list.viewport, 0.0, -middle) {
            return Err("hover list was not painted".into());
        }
        let viewport = window
            .painted_bounds(list.viewport)
            .ok_or("hover list was not painted")?;
        // Two points 25pt apart are always over different rows of about 25pt.
        let left = viewport.x + 40.0;
        let (upper, lower) = ((left, viewport.y + 100.0), (left, viewport.y + 125.0));
        window.move_pointer(lower);
        let keep = sample >= MOUNT_WARMUP;
        for update in 0..2 * UPDATES {
            let point = if update.is_multiple_of(2) {
                upper
            } else {
                lower
            };
            let hover = input_frame(&mut window, |window| window.move_pointer(point))?;
            let down = input_frame(&mut window, |window| window.press_down(point))?;
            let up = input_frame(&mut window, |window| window.release(point))?;
            let delta = if update.is_multiple_of(2) {
                -37.0
            } else {
                37.0
            };
            let scroll = input_frame(&mut window, |window| window.scroll_at(point, 0.0, delta))?;
            if keep && update >= 2 * UPDATE_WARMUP {
                samples.hover.push(hover);
                samples.press.extend([down, up]);
                samples.scroll.push(scroll);
            }
        }
    }
    Ok(samples)
}

fn measure_focus(rows: usize) -> Result<(Vec<Duration>, Vec<Duration>)> {
    use dekto_core::{Batch, Kind, NodeId, Op, Overlay, PROTOCOL_VERSION, Props, Style};
    let mut tab = Vec::new();
    let mut visible = Vec::new();
    for _ in 0..WINDOWS {
        let mut window = Headless::new()?;
        let mut operations = Vec::new();
        for index in 0..rows {
            let id = NodeId::new(65536 + u64::try_from(index)?)?;
            operations.push(Op::Create {
                id,
                kind: Kind::View(Props {
                    focusable: true.into(),
                    style: Style {
                        height: Some(dekto_core::Length::Points(dekto_core::NonNegative::new(
                            1.0,
                        )?)),
                        shrink: Some(dekto_core::NonNegative::new(0.0)?),
                        ..Style::default()
                    }
                    .into(),
                    focus_style: Overlay::new(Style {
                        background: Some(dekto_core::Color::from([255, 0, 0, 255]).into()),
                        ..Style::default()
                    }),
                    ..Props::default()
                }),
            });
            operations.push(Op::Append {
                parent: window.root(),
                child: id,
            });
        }
        window.handle().submit(Batch {
            version: PROTOCOL_VERSION,
            ops: operations,
        })?;
        window.apply_next()?;
        window.render_pass();
        for _ in 0..UPDATES {
            window.key("tab", dekto_core::Modifiers::default(), false, false);
            tab.push(input_frame(&mut window, |window| {
                window.native_key_frame("tab");
            })?);
            window.press_down((0.5, 0.5));
            window.release((0.5, 0.5));
            window.render_pass();
            visible.push(input_frame(&mut window, |window| {
                window.native_key_frame("a");
            })?);
        }
    }
    Ok((tab, visible))
}

/// Uses the scroll benchmark's geometry, adding only focusability and a paint overlay.
fn measure_scroll_focus(rows: usize) -> Result<(Vec<Duration>, Vec<Duration>)> {
    use dekto_core::{Color, Kind, Op, Overlay, Style};
    use std::collections::HashSet;
    let mut tab = Vec::new();
    let mut visible = Vec::new();
    for sample in 0..WINDOWS {
        let mut window = Headless::new()?;
        let mut list = shapes::scroll_list(rows, window.root(), 0)?;
        let row_ids: HashSet<_> = list.rows.iter().copied().collect();
        for batch in &mut list.batches {
            for operation in &mut batch.ops {
                if let Op::Create {
                    id,
                    kind: Kind::View(props),
                } = operation
                    && row_ids.contains(id)
                {
                    props.focusable = true.into();
                    props.focus_style = Overlay::new(Style {
                        background: Some(Color::from([255, 0, 0, 255]).into()),
                        ..Style::default()
                    });
                }
            }
            window.handle().submit(batch.clone())?;
            window.apply_next()?;
        }
        window.native_key_frame("tab");
        // Include both transitions inside the viewport and reveals beyond its edge.
        for update in 0..4 * UPDATES {
            let elapsed = input_frame(&mut window, |window| window.native_key_frame("tab"))?;
            let row = *list.rows.get(update + 1).ok_or("missing focus row")?;
            let bounds = window
                .painted_bounds(row)
                .ok_or("focused row was not revealed")?;
            let point = (bounds.x + 2.0, bounds.y + bounds.height - 2.0);
            window.press_down(point);
            window.release((639.0, 479.0));
            let ring = input_frame(&mut window, |window| window.native_key_frame("a"))?;
            if sample >= MOUNT_WARMUP && update >= UPDATE_WARMUP {
                tab.push(elapsed);
                visible.push(ring);
            }
        }
        if window
            .scroll_offset(list.viewport)
            .is_none_or(|offset| offset.y <= 0.0)
        {
            return Err("Tab must reveal rows beyond the viewport".into());
        }
    }
    Ok((tab, visible))
}

fn report_scroll_and_hover() -> Result<()> {
    for rows in COUNTS {
        let (mut tab, mut visible) = measure_scroll_focus(rows)?;
        for (metric, values) in [
            ("tab_frame", &mut tab),
            ("focus_visible_frame", &mut visible),
        ] {
            print_row(
                format_args!("test,{rows},scroll_list,distinct,{metric}"),
                3,
                values,
            )?;
        }
        let mut samples = measure_scroll(rows)?;
        print_row(
            format_args!("test,{rows},scroll_list,distinct,scroll_frame"),
            3,
            &mut samples,
        )?;
    }
    for rows in COUNTS {
        let mut samples = measure_hover(rows)?;
        for (metric, values) in [
            ("hover_frame", &mut samples.hover),
            ("press_frame", &mut samples.press),
            ("hover_scroll_frame", &mut samples.scroll),
        ] {
            print_row(
                format_args!("test,{rows},hover_list,distinct,{metric}"),
                3,
                values,
            )?;
        }
    }
    Ok(())
}

/// Tab and focus-visible frame costs over 5k and 20k focusable siblings.
pub(crate) fn report_focus() -> Result<()> {
    for rows in COUNTS {
        let (mut tab, mut visible) = measure_focus(rows)?;
        for (metric, values) in [
            ("tab_frame", &mut tab),
            ("focus_visible_frame", &mut visible),
        ] {
            print_row(
                format_args!("test,{rows},focus_siblings,repeated,{metric}"),
                3,
                values,
            )?;
        }
    }
    Ok(())
}

/// The default run: every existing shape, then scroll, hover, the lists unless
/// `with_lists` is false, and focus. With `platform_text`, only the `app` shape rows.
pub(crate) fn report_existing_shapes(platform_text: bool, with_lists: bool) -> Result<()> {
    println!("text,nodes,shape,labels,metric,median_ms,p95_ms,samples");
    let configurations: Vec<(usize, Shape, Labels)> = if platform_text {
        vec![
            (5_000, Shape::App, Labels::Repeated),
            (5_000, Shape::App, Labels::Distinct),
            (20_000, Shape::App, Labels::Repeated),
            (20_000, Shape::App, Labels::Distinct),
        ]
    } else {
        COUNTS
            .into_iter()
            .flat_map(|count| {
                [
                    (count, Shape::Siblings, Labels::Repeated),
                    (count, Shape::App, Labels::Repeated),
                    (count, Shape::Reflow, Labels::Distinct),
                ]
            })
            .collect()
    };
    for (count, shape, labels) in configurations {
        let mut samples = measure(shape, count, labels, platform_text)?;
        for (metric, values) in [
            ("first_mount", &mut samples.mount),
            ("paint_only_update", &mut samples.recolour),
            ("text_width_update", &mut samples.widen),
            ("text_reflow_update", &mut samples.relabel),
            ("no_change_frame", &mut samples.unchanged),
        ] {
            print_row(
                format_args!(
                    "{},{count},{},{},{metric}",
                    if platform_text { "platform" } else { "test" },
                    shape.name(),
                    match labels {
                        Labels::Repeated => "repeated",
                        Labels::Distinct => "distinct",
                    },
                ),
                3,
                values,
            )?;
        }
    }
    if !platform_text {
        report_scroll_and_hover()?;
        if with_lists {
            report_lists()?;
        }
    }
    if !platform_text {
        report_focus()?;
    }
    Ok(())
}
