use super::*;

#[test]
#[expect(
    clippy::float_cmp,
    reason = "integer-point rows at scale 1 paint at exact bounds"
)]
fn extra_row_probe_paints_one_header_sized_subtree() -> Result<()> {
    for measured in [false, true] {
        for horizontal in [false, true] {
            let mut window = Headless::new()?;
            let mut batch = tansy_core::Batch {
                version: tansy_core::PROTOCOL_VERSION,
                ops: Vec::new(),
            };
            add_sticky_probe_row(
                &mut batch,
                window.root(),
                StickyShape {
                    rows: 10_000,
                    measured,
                    horizontal,
                    variant: "ordinary",
                    scale: 1,
                },
            )?;
            window.handle().submit(batch)?;
            frame(&mut window)?;
            let bounds = window
                .painted_bounds(shapes::node(0)?)
                .ok_or("probe row was not painted")?;
            assert_eq!(
                if horizontal {
                    bounds.width
                } else {
                    bounds.height
                },
                if measured { 35.0 } else { 25.0 }
            );
            assert_eq!((bounds.x, bounds.y), (0.0, 0.0));
        }
    }
    Ok(())
}

#[test]
fn section_shapes_keep_bounded_work_and_coalesce_stalled_replies() -> Result<()> {
    for measured in [false, true] {
        let shape = StickyShape {
            rows: 10_000,
            measured,
            horizontal: false,
            variant: "stalled",
            scale: 1,
        };
        let mut bench = StickyBench::new(shape, true)?;
        let metrics = bench.run()?;
        assert!(metrics.stats.posts > metrics.stats.answers);
        assert!(bench.max_computations <= 32);
        assert!(bench.max_admitted <= 512);
        assert!(bench.mounted_runs <= 3);
    }
    Ok(())
}

#[test]
fn section_edits_and_nested_placeholder_scripts_complete() -> Result<()> {
    for measured in [false, true] {
        for variant in ["prepend", "delete_active", "correction", "nested"] {
            let mut bench = StickyBench::new(
                StickyShape {
                    rows: 10_000,
                    measured,
                    horizontal: false,
                    variant,
                    scale: 2,
                },
                true,
            )?;
            bench.run()?;
            assert!(bench.max_admitted <= 512);
        }
    }
    Ok(())
}

#[test]
fn hidden_and_empty_boundaries_remain_bounded() -> Result<()> {
    for variant in ["hidden_header", "zero_header", "empty_sections"] {
        let mut bench = StickyBench::new(
            StickyShape {
                rows: 10_000,
                measured: true,
                horizontal: false,
                variant,
                scale: 1,
            },
            true,
        )?;
        bench.run()?;
        assert!(
            bench.max_comparisons
                <= 2 * (bench.headers.len() + 1).next_power_of_two().ilog2() as usize + 32
        );
    }
    Ok(())
}
