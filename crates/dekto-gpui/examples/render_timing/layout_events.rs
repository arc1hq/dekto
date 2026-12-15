//! `-- --layout-events-only` times frames of 5,000 and 20,000 nodes of the `reflow` shape,
//! a column of rows that each hold a wrapping paragraph, with no element that declares
//! `layout_change` and with 1,000 rows that do (CTL-1).
//!
//! `text_reflow_update` adds or removes a line in the first row, which gives every observed
//! row another frame. In `paint_only_update` and `no_change_frame` no frame of an element
//! changes, and in `scroll_frame` the rows move with a `ScrollView` around them.
//!
//! Gates: the mount and each `text_reflow_update` post one `layout_change` for every
//! observed row in the frame that draws them, and the other frames post none.
//!
//! CSV is `nodes,observers,metric,median_ms,p95_ms,samples`.

use crate::bench::{Result, print_row};
use crate::frames::{MOUNT_WARMUP, UPDATE_WARMUP, UPDATES, WINDOWS, frame, input_frame, scaled};
use dekto_core::{EventKind, Kind, Length, NodeId, NonNegative, Op, Props, Scroll, Style};
use dekto_gpui::{
    headless::Headless,
    shapes::{self, Labels, Shape},
};
use std::time::Duration;

const NODES: [usize; 2] = scaled([5_000, 20_000], [500, 2_000]);
const OBSERVERS: usize = scaled(1_000, 100);

#[derive(Default)]
struct Samples {
    mount: Vec<Duration>,
    recolour: Vec<Duration>,
    relabel: Vec<Duration>,
    unchanged: Vec<Duration>,
    scroll: Vec<Duration>,
}

/// A window-filling `ScrollView` and its content, which the shape's rows go into.
fn scroller(root: NodeId, viewport: NodeId, content: NodeId) -> Result<[Op; 4]> {
    let full = Some(Length::Percent(NonNegative::new(100.0)?));
    let view = |id, props| Op::Create {
        id,
        kind: Kind::View(props),
    };
    Ok([
        view(
            viewport,
            Props {
                scroll: Scroll::Vertical,
                style: Style {
                    width: full,
                    height: full,
                    ..Style::default()
                }
                .into(),
                ..Props::default()
            },
        ),
        view(
            content,
            Props {
                style: Style {
                    shrink: Some(NonNegative::ZERO),
                    ..Style::default()
                }
                .into(),
                ..Props::default()
            },
        ),
        Op::Append {
            parent: root,
            child: viewport,
        },
        Op::Append {
            parent: viewport,
            child: content,
        },
    ])
}

/// Fails unless `window` has posted `expected` `layout_change` events since the last call.
fn posted(window: &mut Headless, expected: usize, frame: &str) -> Result<()> {
    let posted = window
        .take_events()
        .iter()
        .filter(|event| matches!(event.kind, EventKind::LayoutChange(_)))
        .count();
    if posted != expected {
        return Err(format!("{frame} posted {posted} layout events, not {expected}").into());
    }
    Ok(())
}

fn measure(nodes: usize, observers: usize) -> Result<Samples> {
    let mut samples = Samples::default();
    for sample in 0..WINDOWS {
        let mut window = Headless::new()?;
        let (viewport, content) = (shapes::node(0)?, shapes::node(1)?);
        let mut mounted = shapes::mount_from(Shape::Reflow, nodes, content, Labels::Distinct, 2)?;
        let rows = mounted.batch.ops.iter_mut().filter_map(|op| match op {
            Op::Create {
                kind: Kind::View(props),
                ..
            } => Some(props),
            _ => None,
        });
        for row in rows.take(observers) {
            row.layout_change = true;
        }
        mounted
            .batch
            .ops
            .splice(0..0, scroller(window.root(), viewport, content)?);
        window.handle().submit(mounted.batch.clone())?;
        let mount = frame(&mut window)?;
        posted(&mut window, observers, "first_mount")?;
        if sample >= MOUNT_WARMUP {
            samples.mount.push(mount);
        }
        for update in 0..UPDATES {
            let keep = update >= UPDATE_WARMUP;
            window
                .handle()
                .submit(shapes::recolour(&mounted, u8::try_from(update)?))?;
            let recolour = frame(&mut window)?;
            posted(&mut window, 0, "paint_only_update")?;
            let mut relabel = Vec::new();
            for text in [shapes::LONG_LABEL, shapes::SHORT_LABEL] {
                window
                    .handle()
                    .submit(shapes::relabel(mounted.label, text))?;
                relabel.push(frame(&mut window)?);
                posted(&mut window, observers, "text_reflow_update")?;
            }
            let unchanged = window.render_pass();
            posted(&mut window, 0, "no_change_frame")?;
            let mut scroll = Vec::new();
            for delta in [-37.0, 37.0] {
                scroll.push(input_frame(&mut window, |window| {
                    window.scroll_node(viewport, 0.0, delta);
                })?);
                posted(&mut window, 0, "scroll_frame")?;
            }
            if keep {
                samples.recolour.push(recolour);
                samples.relabel.extend(relabel);
                samples.unchanged.push(unchanged);
                samples.scroll.extend(scroll);
            }
        }
    }
    Ok(samples)
}

/// See the module documentation for `--layout-events-only`.
pub(crate) fn report_layout_events() -> Result<()> {
    println!("nodes,observers,metric,median_ms,p95_ms,samples");
    for nodes in NODES {
        for observers in [0, OBSERVERS] {
            let mut samples = measure(nodes, observers)?;
            for (metric, values) in [
                ("first_mount", &mut samples.mount),
                ("paint_only_update", &mut samples.recolour),
                ("text_reflow_update", &mut samples.relabel),
                ("no_change_frame", &mut samples.unchanged),
                ("scroll_frame", &mut samples.scroll),
            ] {
                print_row(format_args!("{nodes},{observers},{metric}"), 3, values)?;
            }
        }
    }
    Ok(())
}
