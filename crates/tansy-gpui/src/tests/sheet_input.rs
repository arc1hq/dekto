//! Sheet input uses the production surface path.
use crate::headless::Headless;
use crate::tests::{fixtures::*, *};
use tansy_core::{Layer, Overlay, SheetLayer};

fn layer(open: bool) -> Layer {
    Layer::Sheet(SheetLayer { open })
}

fn sheet() -> Props {
    Props {
        view: layer(true).into(),
        // SH-3 owns native panel placement; pin this input fixture in the viewport.
        style: Style {
            position: Some(tansy_core::Position::Absolute),
            ..sized(200.0, 100.0)
        }
        .into(),
        ..Props::default()
    }
}

fn apply(native: &mut Headless, ops: Vec<Op>) -> TestResult {
    native.handle().submit(batch(ops))?;
    native.apply_next()?;
    Ok(())
}

#[test]
fn opening_clears_background_hover_and_blocks_an_existing_press_release() -> TestResult {
    let mut native = Headless::new()?;
    let mut background = pressable(sized(640.0, 480.0));
    background.hover_style = Overlay::new(Style {
        background: Some(tansy_core::Color::from([1, 2, 3, 255])),
        ..Style::default()
    });
    apply(&mut native, vec![view(65536, background), append(0, 65536)])?;
    native.move_pointer((10.0, 10.0));
    native.press_down((10.0, 10.0));
    assert!(native.hovered().contains(&id(65536)));
    apply(&mut native, vec![view(65537, sheet()), append(0, 65537)])?;
    assert!(!native.hovered().contains(&id(65536)));
    native.release((10.0, 10.0));
    assert!(
        !native
            .take_events()
            .iter()
            .any(|event| event.kind == EventKind::Press)
    );
    Ok(())
}
#[test]
fn sheet_blocks_scrollview_and_list_wheel_but_allows_its_own_scroll() -> TestResult {
    for list in [false, true] {
        let mut native = Headless::new()?;
        let shape = if list {
            crate::shapes::list(100, native.root(), 0)?
        } else {
            crate::shapes::scroll_list(100, native.root(), 0)?
        };
        for batch in shape.batches {
            native.handle().submit(batch)?;
            native.apply_next()?;
        }
        let before = native.scroll_offset(shape.viewport);
        apply(&mut native, vec![view(70000, sheet()), append(0, 70000)])?;
        native.scroll_at((10.0, 10.0), 0.0, -40.0);
        assert_eq!(native.scroll_offset(shape.viewport), before);
        let mut scroll = styled(sized(200.0, 100.0));
        scroll.scroll = tansy_core::Scroll::Vertical;
        apply(
            &mut native,
            vec![
                view(70001, scroll),
                append(70000, 70001),
                view(
                    70002,
                    styled(Style {
                        shrink: Some(NonNegative::new(0.0)?),
                        ..sized(200.0, 1000.0)
                    }),
                ),
                append(70001, 70002),
            ],
        )?;
        native.scroll_at((10.0, 10.0), 0.0, -40.0);
        assert!(
            native
                .scroll_offset(id(70001))
                .is_some_and(|offset| offset.y != 0.0)
        );
        assert_eq!(native.scroll_offset(shape.viewport), before);
    }
    Ok(())
}

#[test]
fn sheet_occludes_outside_pointer_and_does_not_light_dismiss() -> TestResult {
    let mut native = Headless::new()?;
    apply(
        &mut native,
        vec![
            view(65536, pressable(sized(640.0, 480.0))),
            append(0, 65536),
            view(65537, sheet()),
            append(0, 65537),
        ],
    )?;
    native.take_events();
    native.press_down((600.0, 450.0));
    native.release((600.0, 450.0));
    assert!(
        !native
            .take_events()
            .iter()
            .any(|event| matches!(event.kind, EventKind::Press | EventKind::RequestClose))
    );
    Ok(())
}
