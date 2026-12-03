//! `-- --a11y` isolates snapshot build and modeled publication after each drawn
//! frame, with explicit active/inactive gating. It excludes GPUI subtree insertion,
//! repair, listener allocation, consumer diff and platform adapter work. Each shape
//! and frame type discards eight warm-up frames and prints 24 raw samples.

use crate::bench::Result;
use dekto_gpui::shapes;

/// Isolates accessibility work after each production frame; excludes platform adapter work.
pub(crate) fn report_accessibility() -> Result<()> {
    println!("shape,frame,active,build_ms,publish_ms,total_ms,nodes,listeners,builds");
    for name in ["list", "scroll", "app"] {
        let mut harness = shapes::AccessibilityHarness::new()?;
        let shape = shapes::accessibility_shape(name)?;
        for batch in shape.batches {
            harness.apply(batch)?;
        }
        if !harness.scroll(shape.middle) {
            return Err("initial scroll did not move".into());
        }
        for active in [false, true] {
            for metric in ["no_change", "scroll", "text"] {
                for frame in 0..32 {
                    match metric {
                        "scroll" => {
                            if !harness.scroll(if frame % 2 == 0 { -37.0 } else { 37.0 }) {
                                return Err("measured scroll did not move".into());
                            }
                        }
                        "text" => harness.apply(shapes::relabel(
                            shape.label,
                            if frame % 2 == 0 {
                                shapes::WIDER_LABEL
                            } else {
                                shapes::SHORT_LABEL
                            },
                        ))?,
                        _ => harness.redraw(),
                    }
                    let sample = harness.publish(active);
                    if frame >= 8 {
                        println!(
                            "{name},{metric},{active},{:.6},{:.6},{:.6},{},{},{}",
                            sample.build.as_secs_f64() * 1000.0,
                            sample.emit.as_secs_f64() * 1000.0,
                            (sample.build + sample.emit).as_secs_f64() * 1000.0,
                            sample.nodes,
                            sample.listeners,
                            sample.builds
                        );
                    }
                }
            }
        }
    }
    Ok(())
}
