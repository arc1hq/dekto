use super::*;

#[test]
fn rejected_focus_probe_does_not_force_a_frame() -> Result<()> {
    let mut window = Headless::new()?;
    let before = window.frames();
    window.timed_focus_reveal(dekto_core::NodeId::new(999_999)?);
    assert_eq!(window.frames(), before);
    assert!(window.take_events().is_empty());
    Ok(())
}

#[test]
fn rejected_placeholder_probe_does_not_force_a_frame() -> Result<()> {
    let shape = StickyShape {
        rows: 10_000,
        measured: false,
        horizontal: false,
        variant: "ordinary",
        scale: 1,
    };
    let mut bench = StickyFocusBench::new(shape, true, false)?;
    for row in [bench.header + 30, shape.rows] {
        bench.window.take_events();
        let before = bench.window.frames();
        bench
            .window
            .timed_placeholder_reveal(StickyFocusBench::list()?, row);
        assert_eq!(bench.window.frames(), before);
        assert!(bench.window.take_events().is_empty());
    }
    Ok(())
}

#[test]
fn production_tab_waits_for_each_gap_and_reveals_under_headers() -> Result<()> {
    for measured in [false, true] {
        for horizontal in [false, true] {
            for sticky in [false, true] {
                let shape = StickyShape {
                    rows: 10_000,
                    measured,
                    horizontal,
                    variant: "ordinary",
                    scale: 1,
                };
                let metrics = sticky_focus_samples(shape, sticky)?;
                assert_eq!(metrics.stats.posts, 24);
                assert_eq!(metrics.stats.answers, 24);
            }
        }
    }
    Ok(())
}
