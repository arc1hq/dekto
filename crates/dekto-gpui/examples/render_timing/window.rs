//! `-- --window-drag-only` times a primary press-down and release, each with its
//! drawn frame, at the bottom of a depth-64 chain under a `window_drag` View (the
//! claim walks all 65 nodes) and under a plain View (the ordinary press pipeline).
//! CSV is `shape,depth,metric,median_ms,p95_ms,samples`, 100 samples after 20
//! warmups. Each claimed sample asserts that a paragraph selection survived it and
//! each plain one that it was cleared, so a claim that silently fails is an error.

use crate::bench::{Result, print_row};
use dekto_gpui::headless::Headless;
use std::time::Instant;

/// A depth-64 chain under a `window_drag` View (or a plain View for the control row)
/// beside one selectable paragraph, which tells a claim from an ordinary press.
fn window_drag_page(window: &mut Headless, region: bool) -> Result<()> {
    use dekto_core::{Batch, Kind, NodeId, Op, Overlay, Props, ViewDeclarations};
    let mut ops = Vec::new();
    let mut parent = window.root();
    for depth in 0..64_u64 {
        let id = NodeId::new(65_536 + depth)?;
        let props = match depth {
            0 => Props {
                view: ViewDeclarations {
                    window_drag: region,
                    ..ViewDeclarations::default()
                }
                .into(),
                ..Props::default()
            },
            // A hover tint gives the innermost node a region, so the walk starts there.
            63 => Props {
                hover_style: Overlay::new(dekto_core::Style {
                    opacity: Some(dekto_core::Opacity::new(0.5)?),
                    ..dekto_core::Style::default()
                }),
                style: dekto_core::Style {
                    width: Some(dekto_core::Length::Points(dekto_core::NonNegative::new(
                        20.0,
                    )?)),
                    height: Some(dekto_core::Length::Points(dekto_core::NonNegative::new(
                        20.0,
                    )?)),
                    ..dekto_core::Style::default()
                }
                .into(),
                ..Props::default()
            },
            _ => Props::default(),
        };
        ops.push(Op::Create {
            id,
            kind: Kind::View(props),
        });
        ops.push(Op::Append { parent, child: id });
        parent = id;
    }
    let paragraph = NodeId::new(70_000)?;
    let content = NodeId::new(70_001)?;
    ops.extend([
        Op::Create {
            id: paragraph,
            kind: Kind::Text(Props {
                selectable: true,
                ..Props::default()
            }),
        },
        Op::Create {
            id: content,
            kind: Kind::Raw("Selected words stay selected".into()),
        },
        Op::Append {
            parent: paragraph,
            child: content,
        },
        Op::Append {
            parent: window.root(),
            child: paragraph,
        },
    ]);
    window.handle().submit(Batch {
        version: dekto_core::PROTOCOL_VERSION,
        ops,
    })?;
    window.apply_next()?;
    Ok(())
}

/// See the module documentation for `--window-drag-only`.
pub(crate) fn report_window_drag() -> Result<()> {
    const SAMPLES: usize = 100;
    const WARMUP: usize = 20;
    println!("shape,depth,metric,median_ms,p95_ms,samples");
    for (shape, region) in [("window_drag_claim", true), ("plain_press", false)] {
        let mut window = Headless::new()?;
        window_drag_page(&mut window, region)?;
        let word = (4.0, 30.0);
        window.press_down_with(word, 2, false);
        window.release(word);
        if window.text_selection().is_none() {
            return Err("window drag benchmark failed to select its paragraph".into());
        }
        let mut samples = Vec::new();
        for sample in 0..SAMPLES + WARMUP {
            let start = Instant::now();
            window.press_down((10.0, 10.0));
            window.release((10.0, 10.0));
            let elapsed = start.elapsed();
            // A claim leaves the selection alone; an ordinary press clears it.
            if window.text_selection().is_some() != region {
                return Err("window drag benchmark press resolved the wrong way".into());
            }
            if !region {
                window.press_down_with(word, 2, false);
                window.release(word);
            }
            if sample >= WARMUP {
                samples.push(elapsed);
            }
        }
        if !window.take_events().is_empty() {
            return Err("window drag benchmark posted events".into());
        }
        print_row(format_args!("{shape},64,press_release"), 6, &mut samples)?;
    }
    Ok(())
}
