//! Conversion and fallback of platform selection colours, without `AppKit`.
use super::{FALLBACK, SelectionColors, platform, srgb};
use crate::system_colors::SystemColors;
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
    for (appearance, scheme) in [
        (
            gpui::WindowAppearance::Light,
            dekto_core::ColorScheme::Light,
        ),
        (gpui::WindowAppearance::Dark, dekto_core::ColorScheme::Dark),
    ] {
        let colors = window.update(|window, _| platform(window, appearance));
        assert_eq!(colors.selection, SelectionColors::FALLBACK);
        assert_eq!(colors.system, SystemColors::measured(scheme));
        assert!(close(colors.selection.active.a, 0.35));
    }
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

/// What `AppKit` itself answers, with no window and so no display: a name is the very
/// colour native draws itself where it has one, and the pressed ones differ from those at rest.
#[cfg(target_os = "macos")]
#[test]
fn the_names_read_appkit() {
    use dekto_core::SystemColor;
    use gpui::WindowAppearance;
    use objc2_foundation::ns_string;
    for (appearance, name, ink) in [
        (
            WindowAppearance::Light,
            ns_string!("NSAppearanceNameAqua"),
            0.0,
        ),
        (
            WindowAppearance::Dark,
            ns_string!("NSAppearanceNameDarkAqua"),
            1.0,
        ),
    ] {
        let native = objc2_app_kit::NSAppearance::appearanceNamed(name).expect("a system name");
        let colors = super::native::under(&native, appearance);
        let (selection, system) = (colors.selection, colors.system);
        assert_eq!(system.scheme(), crate::appearance::scheme(appearance));
        let label = system.get(SystemColor::Label);
        assert_eq!((label.s, label.l), (0.0, ink));
        let same: [(SystemColor, Hsla); 7] = [
            (SystemColor::Label, selection.ink.label),
            (SystemColor::Placeholder, selection.ink.placeholder),
            (SystemColor::SecondaryLabel, selection.secondary_label),
            (SystemColor::WindowBackground, selection.window_background),
            (SystemColor::Selection, selection.content_active),
            (
                SystemColor::SelectedLabel,
                selection.alternate_selected_text,
            ),
            (SystemColor::FocusRing, selection.stepper.ring),
        ];
        for (name, native) in same {
            assert_eq!(system.get(name), native, "{name:?}");
        }
        for (rest, pressed) in [
            (SystemColor::Accent, SystemColor::AccentPressed),
            (SystemColor::Destructive, SystemColor::DestructivePressed),
        ] {
            assert_ne!(system.get(rest), system.get(pressed), "{pressed:?}");
        }
        // Still a red, whatever accent the person has.
        let red = system.get(SystemColor::DestructivePressed);
        assert!(red.s > 0.5 && !(0.05..0.95).contains(&red.h), "{red:?}");
    }
}

/// Which of `AppKit`'s catalogue colours each name asks for, as the colour itself says.
/// Comparing what they draw would not do: the three backgrounds, for one, look alike.
#[cfg(target_os = "macos")]
#[test]
fn each_name_is_the_appkit_colour_it_stands_for() {
    use dekto_core::{SystemColor, WireEnum};
    use objc2::runtime::NSObjectProtocol;
    use objc2_foundation::NSString;
    let catalogue = [
        (SystemColor::Label, "labelColor"),
        (SystemColor::SecondaryLabel, "secondaryLabelColor"),
        (SystemColor::TertiaryLabel, "tertiaryLabelColor"),
        (SystemColor::Placeholder, "placeholderTextColor"),
        (SystemColor::Link, "linkColor"),
        (SystemColor::Separator, "separatorColor"),
        (SystemColor::WindowBackground, "windowBackgroundColor"),
        (SystemColor::ControlBackground, "controlBackgroundColor"),
        (SystemColor::TextBackground, "textBackgroundColor"),
        (SystemColor::Fill, "secondarySystemFillColor"),
        (SystemColor::Accent, "controlAccentColor"),
        (SystemColor::Selection, "selectedContentBackgroundColor"),
        (
            SystemColor::SelectedLabel,
            "alternateSelectedControlTextColor",
        ),
        (SystemColor::Destructive, "systemRedColor"),
        (SystemColor::FocusRing, "keyboardFocusIndicatorColor"),
    ];
    // `AppKit` has no name for the two pressed colours, which are made from those at rest.
    for pressed in [SystemColor::AccentPressed, SystemColor::DestructivePressed] {
        assert!(crate::system_colors::native::color(pressed).is_none());
    }
    assert_eq!(catalogue.len() + 2, SystemColor::SPELLINGS.len());
    for (name, expected) in catalogue {
        let color = crate::system_colors::native::color(name).expect("macOS 14 or newer");
        let description = color
            .description()
            .downcast::<NSString>()
            .expect("a string");
        let description = description.to_string();
        assert_eq!(
            description.split(' ').next_back(),
            Some(expected),
            "{name:?}: {description}"
        );
    }
}
