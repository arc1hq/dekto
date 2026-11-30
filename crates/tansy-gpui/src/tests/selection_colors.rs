//! Conversion and fallback of platform selection colours, without `AppKit`.
use super::{FALLBACK, SelectionColors, platform, srgb};
use gpui::{Hsla, TestAppContext};

fn rgba(color: Hsla) -> gpui::Rgba {
    color.to_rgb()
}

fn close(left: f32, right: f32) -> bool {
    (left - right).abs() < 1e-5
}

#[test]
fn finite_components_convert_and_keep_their_alpha() {
    let converted = srgb(0.25, 0.5, 0.75, 0.6).map(rgba);
    let Some(converted) = converted else {
        unreachable!("finite components convert");
    };
    assert!(close(converted.r, 0.25));
    assert!(close(converted.g, 0.5));
    assert!(close(converted.b, 0.75));
    assert!(close(converted.a, 0.6));
    let opaque = srgb(0.7, 0.8, 0.95, 1.0).map(|color| color.a);
    assert_eq!(opaque, Some(1.0));
}

#[test]
fn extended_range_components_clamp_and_non_finite_ones_fail() {
    let Some(clamped) = srgb(-0.5, 1.5, 0.5, 2.0).map(rgba) else {
        unreachable!("finite components convert");
    };
    assert!(close(clamped.r, 0.0));
    assert!(close(clamped.g, 1.0));
    assert!(close(clamped.a, 1.0));
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert_eq!(srgb(bad, 0.5, 0.5, 1.0), None);
        assert_eq!(srgb(0.5, bad, 0.5, 1.0), None);
        assert_eq!(srgb(0.5, 0.5, bad, 1.0), None);
        assert_eq!(srgb(0.5, 0.5, 0.5, bad), None);
    }
}

#[test]
fn a_failed_member_falls_back_alone() {
    let blue = srgb(0.0, 0.4, 1.0, 1.0);
    let grey = srgb(0.8, 0.8, 0.8, 1.0);
    let (Some(blue_color), Some(grey_color)) = (blue, grey) else {
        unreachable!("finite components convert");
    };
    assert_eq!(
        SelectionColors::resolved(blue, None, None, None, None, None),
        SelectionColors {
            active: blue_color,
            inactive: FALLBACK,
            ..SelectionColors::FALLBACK
        }
    );
    assert_eq!(
        SelectionColors::resolved(None, grey, None, None, None, None),
        SelectionColors {
            active: FALLBACK,
            inactive: grey_color,
            ..SelectionColors::FALLBACK
        }
    );
    assert_eq!(
        SelectionColors::resolved(None, None, None, None, None, None),
        SelectionColors::FALLBACK
    );
}

#[test]
fn a_window_without_an_appkit_view_reads_the_fallback() {
    let mut app = TestAppContext::single();
    let window = app.add_empty_window();
    let colors = window.update(|window, _| platform(window, gpui::WindowAppearance::Light));
    assert_eq!(colors, SelectionColors::FALLBACK);
    assert!(close(colors.active.a, 0.35));
}

#[test]
fn every_new_member_falls_back_independently() {
    let valid = srgb(0.2, 0.4, 0.6, 0.7);
    let color = valid.expect("finite colour");
    for failed in 0..4 {
        let members = std::array::from_fn(|member| {
            if member == failed {
                srgb(f64::NAN, 0.0, 0.0, 1.0)
            } else {
                valid
            }
        });
        let [
            content_active,
            content_inactive,
            secondary_label,
            alternate_selected_text,
        ] = members;
        let resolved = SelectionColors::resolved(
            valid,
            valid,
            content_active,
            content_inactive,
            secondary_label,
            alternate_selected_text,
        );
        let fallback = SelectionColors::FALLBACK;
        let defaults = [
            fallback.content_active,
            fallback.content_inactive,
            fallback.secondary_label,
            fallback.alternate_selected_text,
        ];
        let actual = [
            resolved.content_active,
            resolved.content_inactive,
            resolved.secondary_label,
            resolved.alternate_selected_text,
        ];
        for (member, (actual, default)) in actual.into_iter().zip(defaults).enumerate() {
            assert_eq!(actual, if member == failed { default } else { color });
        }
        assert_eq!(resolved.active, color);
        assert_eq!(resolved.inactive, color);
    }
}

/// The date bezel pair is picked by the appearance with the rest of the Stepper
/// chrome (DP-FIX-1 measurements), never guessed from another member's lightness.
#[test]
fn the_date_bezel_pair_follows_the_appearance() {
    let grey = |level: f32| Hsla {
        h: 0.0,
        s: 0.0,
        l: level / 255.0,
        a: 1.0,
    };
    for appearance in [
        gpui::WindowAppearance::Dark,
        gpui::WindowAppearance::VibrantDark,
    ] {
        let dark = SelectionColors::FALLBACK
            .with_appearance(appearance)
            .stepper;
        assert_eq!((dark.bezel, dark.bezel_border), (grey(30.0), grey(40.0)));
    }
    for appearance in [
        gpui::WindowAppearance::Light,
        gpui::WindowAppearance::VibrantLight,
    ] {
        let light = SelectionColors::FALLBACK
            .with_appearance(appearance)
            .stepper;
        assert_eq!(
            (light.bezel, light.bezel_border),
            (grey(255.0), grey(243.0))
        );
    }
    // Switching back from Dark restores the Light pair: nothing is left behind.
    let back = SelectionColors::FALLBACK
        .with_appearance(gpui::WindowAppearance::Dark)
        .with_appearance(gpui::WindowAppearance::Light)
        .stepper;
    assert_eq!((back.bezel, back.bezel_border), (grey(255.0), grey(243.0)));
}

/// Each system text ink replaces the appearance's measured member alone (v51).
#[test]
fn a_failed_text_ink_keeps_the_measured_member_alone() {
    use super::TextInks;
    let grey = srgb(0.5, 0.5, 0.5, 0.8);
    let Some(grey_color) = grey else {
        unreachable!("finite components convert");
    };
    let dark = SelectionColors::FALLBACK.with_appearance(gpui::WindowAppearance::Dark);
    assert_eq!(
        dark.with_text_inks(grey, None).ink,
        TextInks {
            label: grey_color,
            placeholder: TextInks::DARK.placeholder,
        }
    );
    assert_eq!(
        dark.with_text_inks(None, grey).ink,
        TextInks {
            label: TextInks::DARK.label,
            placeholder: grey_color,
        }
    );
    assert_eq!(dark.with_text_inks(None, None).ink, TextInks::DARK);
}

/// The window background follows the appearance, and a system value replaces the
/// measured one only when it converted (DARK-TEXT-2).
#[test]
fn the_window_background_follows_the_appearance_and_keeps_it_on_a_failed_read() {
    let to_255 = |color: Hsla| {
        let rgb = rgba(color);
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "rounded channels in [0, 1] fit a byte"
        )]
        [rgb.r, rgb.g, rgb.b, rgb.a].map(|channel| (channel * 255.0).round() as u8)
    };
    let light = SelectionColors::FALLBACK.with_appearance(gpui::WindowAppearance::Light);
    let dark = SelectionColors::FALLBACK.with_appearance(gpui::WindowAppearance::Dark);
    assert_eq!(
        to_255(SelectionColors::FALLBACK.window_background),
        [255; 4]
    );
    assert_eq!(to_255(light.window_background), [255; 4]);
    assert_eq!(to_255(dark.window_background), [30, 30, 30, 255]);
    assert_eq!(
        to_255(
            dark.with_appearance(gpui::WindowAppearance::Light)
                .window_background
        ),
        [255; 4]
    );
    assert_eq!(dark.with_window_background(None), dark);
    let Some(system) = srgb(0.2, 0.1, 0.1, 1.0) else {
        unreachable!("finite components convert");
    };
    assert_eq!(
        dark.with_window_background(Some(system)),
        SelectionColors {
            window_background: system,
            ..dark
        }
    );
}

#[test]
fn the_system_insertion_point_replaces_the_measured_one_and_a_failed_read_keeps_it() {
    let dark = SelectionColors::FALLBACK.with_appearance(gpui::WindowAppearance::Dark);
    assert_eq!(
        dark.insertion_point,
        crate::selection_colors::INSERTION_POINT
    );
    assert_eq!(dark.with_insertion_point(None), dark);
    let Some(system) = srgb(0.6, 0.2, 0.8, 1.0) else {
        unreachable!("finite components convert");
    };
    assert_eq!(
        dark.with_insertion_point(Some(system)),
        SelectionColors {
            insertion_point: system,
            ..dark
        }
    );
}
