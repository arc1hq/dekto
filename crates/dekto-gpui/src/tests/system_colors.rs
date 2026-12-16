//! System colours by name (HUE-1): a style colour may name a colour macOS defines, and the
//! window draws what the system has for it. A new appearance, accent or contrast repaints
//! every node in the pass that [`super::color_pairs`] covers, with no batch, no event to
//! JS and no layout.
use super::animation::{advance, assert_rgba, background, fading, restyle};
use super::color_pairs::{BOX, assert_every_kind, every_kind, filled, flip, notice, open};
use super::support::{TestSystemColors, TestWindow, hsla};
use super::{fixtures::*, *};
use crate::selection_colors::{SelectionColors, TextInks};
use crate::system_colors::SystemColors;
use dekto_core::{Color, ColorScheme, ColorValue, SystemColor, TransitionEasing, WireEnum};
use gpui::WindowAppearance;
use std::cell::Cell;

/// Each name with what look-d's probe read for it in Light and in Dark, or what Dekto
/// itself draws in that colour where it has an older number. The two pressed ones are
/// made from the colour at rest, and hue-5c's probe of a held `NSButton` is within two levels
/// of them.
const MEASURED: [(SystemColor, [u8; 4], [u8; 4]); 17] = [
    (SystemColor::Label, [0, 0, 0, 216], [255, 255, 255, 216]),
    (
        SystemColor::SecondaryLabel,
        [0, 0, 0, 127],
        [255, 255, 255, 140],
    ),
    (
        SystemColor::TertiaryLabel,
        [0, 0, 0, 66],
        [255, 255, 255, 63],
    ),
    (
        SystemColor::Placeholder,
        [0, 0, 0, 128],
        [255, 255, 255, 140],
    ),
    (SystemColor::Link, [0, 104, 218, 255], [65, 156, 255, 255]),
    (SystemColor::Separator, [0, 0, 0, 26], [255, 255, 255, 25]),
    (
        SystemColor::WindowBackground,
        [255, 255, 255, 255],
        [30, 30, 30, 255],
    ),
    (
        SystemColor::ControlBackground,
        [255, 255, 255, 255],
        [30, 30, 30, 255],
    ),
    (
        SystemColor::TextBackground,
        [255, 255, 255, 255],
        [30, 30, 30, 255],
    ),
    (SystemColor::Fill, [0, 0, 0, 20], [255, 255, 255, 20]),
    (SystemColor::Accent, [0, 122, 255, 255], [0, 122, 255, 255]),
    (
        SystemColor::AccentPressed,
        [0, 110, 230, 255],
        [26, 135, 255, 255],
    ),
    (
        SystemColor::Selection,
        [0, 100, 225, 255],
        [0, 89, 209, 255],
    ),
    (
        SystemColor::SelectedLabel,
        [255, 255, 255, 255],
        [255, 255, 255, 255],
    ),
    (
        SystemColor::Destructive,
        [255, 56, 60, 255],
        [255, 66, 69, 255],
    ),
    (
        SystemColor::DestructivePressed,
        [230, 50, 54, 255],
        [255, 85, 88, 255],
    ),
    (
        SystemColor::FocusRing,
        [43, 103, 237, 128],
        [43, 103, 237, 128],
    ),
];

/// Another accent than the measured one.
pub(super) const PURPLE: Color = Color {
    r: 150,
    g: 60,
    b: 170,
    a: 255,
};
pub(super) const ACCENT: ColorValue = ColorValue::System(SystemColor::Accent);

/// The measured colours with `accent` as the person's accent.
fn accented(scheme: ColorScheme, accent: Option<Color>) -> SystemColors {
    SystemColors::of(scheme, |name| {
        accent.filter(|_| name == SystemColor::Accent).map(hsla)
    })
}

/// An active window that reads its accent from the returned cell, as a real one reads the
/// person's setting. `None` is the measured accent.
pub(super) fn open_with_accent(app: &mut TestAppContext) -> (TestWindow, Rc<Cell<Option<Color>>>) {
    let accent = Rc::new(Cell::new(None));
    let read = accent.clone();
    app.update(|cx| {
        cx.set_global(TestSystemColors(Rc::new(move |scheme| {
            accented(scheme, read.get())
        })));
    });
    (open(app), accent)
}

#[test]
fn every_name_draws_its_own_colour_in_each_appearance() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = open(&mut app);
    assert_eq!(MEASURED.len(), SystemColor::SPELLINGS.len());
    for (index, &(name, light, dark)) in MEASURED.iter().enumerate() {
        assert_eq!(Some(&name.as_wire()), SystemColor::SPELLINGS.get(index));
        let node = BOX + index as u64;
        window.commit(vec![
            view(node, styled(filled(ColorValue::System(name), 20.0, 20.0))),
            append(0, node),
        ])?;
        for (scheme, expected) in [(ColorScheme::Light, light), (ColorScheme::Dark, dark)] {
            flip(&mut window, scheme);
            let fill = window.fill(node).map(super::support::rgba8);
            assert_eq!(fill, Some(expected.into()), "{name:?} in {scheme:?}");
        }
    }
    Ok(())
}

/// What the system reads reaches the name it was read for, and one that fails to convert
/// keeps its measured value alone. The two pressed colours have no reading of their own.
#[test]
fn each_name_takes_its_own_reading_and_a_failed_one_its_measured_value() {
    let reading = |name: SystemColor| {
        let index = SystemColor::SPELLINGS
            .iter()
            .position(|spelling| *spelling == name.as_wire())
            .expect("a declared name");
        hsla([u8::try_from(index).expect("few names"), 1, 2, 3].into())
    };
    for scheme in [ColorScheme::Light, ColorScheme::Dark] {
        let measured = SystemColors::measured(scheme);
        let readable = || {
            MEASURED.into_iter().map(|(name, ..)| name).filter(|name| {
                !matches!(
                    name,
                    SystemColor::AccentPressed | SystemColor::DestructivePressed
                )
            })
        };
        for failed in readable() {
            let colors = SystemColors::of(scheme, |name| (name != failed).then(|| reading(name)));
            assert_eq!(colors.scheme(), scheme);
            for name in readable() {
                let expected = if name == failed {
                    measured.get(name)
                } else {
                    reading(name)
                };
                assert_eq!(colors.get(name), expected, "{name:?} without {failed:?}");
            }
        }
    }
}

/// A held button's face follows the accent and the red that the window reads: hue-5c's probe
/// drew an `NSButton` at rest and held under each accent System Settings offers, and with a
/// red bezel. Its bitmap reads up to one level high at rest too, so two are allowed.
#[test]
fn a_held_face_is_the_colour_at_rest_under_a_tenth_of_black_or_white() {
    const LIGHT: [([u8; 3], [u8; 3]); 9] = [
        ([0, 122, 255], [0, 111, 230]),
        ([224, 56, 62], [202, 51, 57]),
        ([247, 130, 27], [223, 118, 24]),
        ([255, 199, 38], [230, 179, 34]),
        ([98, 186, 70], [89, 169, 63]),
        ([149, 61, 150], [134, 55, 136]),
        ([247, 79, 158], [223, 71, 143]),
        ([152, 152, 152], [137, 137, 137]),
        ([255, 56, 60], [230, 51, 54]),
    ];
    const DARK: [([u8; 3], [u8; 3]); 9] = [
        ([0, 122, 255], [25, 136, 255]),
        ([255, 82, 87], [255, 100, 103]),
        ([247, 130, 27], [248, 143, 49]),
        ([255, 198, 0], [255, 204, 25]),
        ([98, 186, 70], [114, 194, 88]),
        ([165, 80, 167], [174, 97, 176]),
        ([247, 79, 158], [248, 96, 168]),
        ([140, 140, 140], [151, 151, 151]),
        ([255, 66, 69], [255, 85, 87]),
    ];
    for (scheme, rows) in [(ColorScheme::Light, LIGHT), (ColorScheme::Dark, DARK)] {
        for ([r, g, b], drawn) in rows {
            let rest = hsla([r, g, b, 255].into());
            let colors = SystemColors::of(scheme, |_| Some(rest));
            for pressed in [SystemColor::AccentPressed, SystemColor::DestructivePressed] {
                let held = super::support::rgba8(colors.get(pressed));
                for (made, read) in [held.r, held.g, held.b].into_iter().zip(drawn) {
                    assert!(
                        made.abs_diff(read) <= 2,
                        "{scheme:?} {rest:?}: {held:?}, not {drawn:?}"
                    );
                }
                assert_eq!(held.a, 255);
            }
        }
    }
}

/// A name and what native draws itself in the same colour agree where nothing can be read.
#[test]
fn a_measured_name_equals_the_colour_native_falls_back_to() {
    for (scheme, appearance, inks) in [
        (ColorScheme::Light, WindowAppearance::Light, TextInks::LIGHT),
        (ColorScheme::Dark, WindowAppearance::Dark, TextInks::DARK),
    ] {
        let system = SystemColors::measured(scheme);
        let native = SelectionColors::FALLBACK.with_appearance(appearance);
        assert_eq!(system.get(SystemColor::Label), inks.label);
        assert_eq!(system.get(SystemColor::Placeholder), inks.placeholder);
        assert_eq!(
            system.get(SystemColor::WindowBackground),
            native.window_background
        );
        assert_eq!(system.get(SystemColor::FocusRing), native.stepper.ring);
    }
}

#[test]
fn a_new_accent_at_activation_redraws_every_name_with_no_batch_no_event_and_no_layout() -> TestResult
{
    let mut app = TestAppContext::single();
    let (mut window, accent) = open_with_accent(&mut app);
    window.commit(every_kind(ACCENT))?;
    let blue = SystemColors::measured(ColorScheme::Light).get(SystemColor::Accent);
    assert_every_kind(&mut window, blue);

    // The person changes it in System Settings, in front of the app.
    window.cx.deactivate_window();
    window.cx.run_until_parked();
    accent.set(Some(PURPLE));
    assert_every_kind(&mut window, blue);
    window.take_events();
    let before = window.counters();
    window.activate();
    let work = window.counters() - before;
    assert_every_kind(&mut window, hsla(PURPLE));
    assert_eq!(work.recolored, 8);
    assert_eq!(work.styled, 0);
    assert_eq!(work.layout_writes, 0);
    assert_eq!(work.measures, 0);
    assert_eq!(work.child_reads, 0);
    assert!(window.take_events().is_empty(), "JS is told nothing");

    // The same colours again, as at every other activation: nothing is resolved or drawn.
    let (before, frames) = (window.counters(), window.frames());
    notice(&mut window);
    assert_eq!(window.counters(), before);
    assert_eq!(window.frames(), frames);
    Ok(())
}

#[test]
fn a_new_accent_snaps_a_colour_in_flight_and_a_state_change_still_fades_between_names() -> TestResult
{
    let fade = |name| Style {
        background: Some(ColorValue::System(name)),
        ..fading([0, 0, 0, 0], 100.0, TransitionEasing::Linear)
    };
    let mut app = TestAppContext::single();
    let (mut window, accent) = open_with_accent(&mut app);
    window.commit(vec![
        view(BOX, styled(fade(SystemColor::WindowBackground))),
        append(0, BOX),
    ])?;
    window.commit(vec![restyle(BOX, fade(SystemColor::Accent))])?;
    let TestWindow { entity, cx, .. } = &mut window;
    advance(cx, 50);
    next(cx);
    // Half way from white to #007aff.
    assert_rgba(
        background(cx, entity, BOX),
        [0.5, f32::midpoint(1.0, 122.0 / 255.0), 1.0, 1.0],
    );
    accent.set(Some(PURPLE));
    notice(&mut window);
    assert_eq!(window.fill(BOX), Some(hsla(PURPLE)));
    next(&mut window.cx);
    assert_eq!(next(&mut window.cx), 0, "nothing runs on");
    Ok(())
}
