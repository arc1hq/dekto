//! An app that stopped because of an error says so over its last frame
//! (`crate::stopped`): drawn above the frame, in the window palette's inks, readable in
//! Light and Dark, following an appearance change.
use super::{fixtures::*, support::TestWindow, *};
use crate::selection_colors::{SelectionColors, TestReader, TextInks};
use crate::stopped::{NOTICE, NoticeInks};
use gpui::{Hsla, WindowAppearance};
use std::cell::Cell;

const BOX: u64 = 65_536;

/// A box over the whole default test window, so the notice is drawn over app content.
fn filled() -> Vec<Op> {
    vec![
        view(
            BOX,
            Props {
                style: Style {
                    width: Some(Length::Percent(NonNegative::new(100.0).unwrap())),
                    height: Some(Length::Percent(NonNegative::new(100.0).unwrap())),
                    ..Style::default()
                }
                .into(),
                ..Props::default()
            },
        ),
        append(0, BOX),
    ]
}

/// The notice's bounds in the latest drawn frame.
fn drawn(window: &mut TestWindow) -> Option<Bounds<gpui::Pixels>> {
    window.draw();
    window.cx.debug_bounds(NOTICE)
}

fn stop(window: &mut TestWindow) {
    window.handler(|surface, _, cx| surface.show_stopped(cx));
}

/// The solid fills of the latest frame's borderless quads with exactly `bounds`, in
/// paint order.
fn fills(window: &mut TestWindow, bounds: Bounds<gpui::Pixels>) -> Vec<Hsla> {
    window.cx.update(|window, _| {
        let scaled = bounds.scale(window.scale_factor());
        window
            .painted_quads()
            .into_iter()
            .filter(|quad| quad.bounds == scaled && quad.border_widths == gpui::Edges::default())
            .filter_map(|quad| quad.background.as_solid())
            .collect()
    })
}

fn viewport(window: &mut TestWindow) -> Bounds<gpui::Pixels> {
    window
        .cx
        .update(|window, _| Bounds::new(point(px(0.0), px(0.0)), window.viewport_size()))
}

#[test]
fn a_stopped_app_s_window_draws_the_notice_over_its_last_frame() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = TestWindow::new(&mut app, filled())?;
    assert_eq!(drawn(&mut window), None, "a running app shows no notice");
    let frame = window.bounds(BOX)?;
    stop(&mut window);
    let notice = drawn(&mut window).ok_or("the notice was not drawn")?;
    // The frame stays: the box is still painted where it was.
    assert_eq!(window.bounds(BOX)?, frame);
    let viewport = viewport(&mut window);
    assert!(
        viewport.contains(&notice.origin),
        "{notice:?} in {viewport:?}"
    );
    assert!(
        notice.size.width > px(40.0) && notice.size.height > px(24.0),
        "padding and a measured line: {notice:?}"
    );
    let centre = notice.center();
    let middle = viewport.center();
    assert!(
        (centre.x - middle.x).abs() < px(1.0) && (centre.y - middle.y).abs() < px(1.0),
        "centred: {centre:?} in {viewport:?}"
    );
    let inks = NoticeInks::of(&SelectionColors::FALLBACK);
    assert_eq!(fills(&mut window, notice), [inks.panel]);
    // The wash covers the window and is painted after the frame's own window fill.
    let washes = fills(&mut window, viewport);
    assert_eq!(washes.last(), Some(&inks.wash), "{washes:?}");
    // Asking again changes nothing and the notice stays for the window's life.
    stop(&mut window);
    assert_eq!(drawn(&mut window), Some(notice));
    Ok(())
}

/// The relative luminance of an sRGB colour, by WCAG 2's formula.
fn luminance(color: gpui::Rgba) -> f32 {
    let linear = |channel: f32| {
        if channel <= 0.039_28 {
            channel / 12.92
        } else {
            ((channel + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(color.r) + 0.7152 * linear(color.g) + 0.0722 * linear(color.b)
}

/// `top` over the opaque `bottom`.
fn over(top: Hsla, bottom: Hsla) -> gpui::Rgba {
    let (top, bottom) = (gpui::Rgba::from(top), gpui::Rgba::from(bottom));
    let mix = |above: f32, below: f32| above * top.a + below * (1.0 - top.a);
    gpui::Rgba {
        r: mix(top.r, bottom.r),
        g: mix(top.g, bottom.g),
        b: mix(top.b, bottom.b),
        a: 1.0,
    }
}

#[test]
fn the_notice_is_the_label_ink_on_the_window_background_and_readable_in_light_and_dark() {
    for (appearance, label) in [
        (WindowAppearance::Light, TextInks::LIGHT.label),
        (WindowAppearance::Dark, TextInks::DARK.label),
    ] {
        let colors = SelectionColors::FALLBACK.with_appearance(appearance);
        let inks = NoticeInks::of(&colors);
        assert_eq!(inks.text, label, "{appearance:?}");
        assert_eq!(inks.panel, colors.window_background, "{appearance:?}");
        assert_eq!(inks.wash, colors.sheet_backdrop, "{appearance:?}");
        assert!((inks.panel.a - 1.0).abs() < f32::EPSILON, "an opaque panel");
        let text = luminance(over(inks.text, inks.panel));
        let panel = luminance(gpui::Rgba::from(inks.panel));
        let contrast = (text.max(panel) + 0.05) / (text.min(panel) + 0.05);
        // WCAG AA for body text.
        assert!(contrast >= 4.5, "{appearance:?}: {contrast}");
    }
}

#[test]
fn the_notice_follows_an_appearance_change_after_the_stop() -> TestResult {
    let palette = Rc::new(Cell::new(SelectionColors::FALLBACK));
    let read = palette.clone();
    let mut app = TestAppContext::single();
    app.update(|cx| cx.set_global(TestReader(Rc::new(move |_| read.get()))));
    let mut window = TestWindow::new(&mut app, filled())?;
    stop(&mut window);
    let notice = drawn(&mut window).ok_or("the notice was not drawn")?;
    assert_eq!(
        fills(&mut window, notice),
        [NoticeInks::of(&SelectionColors::FALLBACK).panel]
    );
    let dark = SelectionColors::FALLBACK.with_appearance(WindowAppearance::Dark);
    palette.set(dark);
    window.handler(|surface, window, cx| surface.refresh_selection_colors(window, cx));
    let notice = drawn(&mut window).ok_or("the notice was not drawn")?;
    assert_eq!(fills(&mut window, notice), [NoticeInks::of(&dark).panel]);
    Ok(())
}

#[test]
fn only_a_stopped_app_s_surface_hands_the_notice_to_its_accessibility_publication() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = TestWindow::new(&mut app, filled())?;
    let handed =
        |window: &mut TestWindow| window.handler(|surface, _, _| surface.stop_announcement());
    assert!(
        handed(&mut window).is_none(),
        "a running app publishes no notice"
    );
    stop(&mut window);
    assert_eq!(handed(&mut window), Some(crate::stopped::announcement()));
    Ok(())
}
