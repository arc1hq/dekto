//! The colours macOS defines by role, as one window draws them, and the window's choice
//! between the members of a colour pair: all that a declared style colour needs to become
//! paint (HUE-1). `selection_colors` reads them with its own, outside render, layout and
//! paint.
use crate::selection_colors::{
    DARK_WINDOW_BACKGROUND, LIGHT_WINDOW_BACKGROUND, SelectionColors, TextInks,
};
use dekto_core::{ColorScheme, SystemColor};
use gpui::{Hsla, rgba};

/// One window's value for each [`SystemColor`], and its scheme.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SystemColors {
    scheme: ColorScheme,
    label: Hsla,
    secondary_label: Hsla,
    tertiary_label: Hsla,
    placeholder: Hsla,
    link: Hsla,
    separator: Hsla,
    window_background: Hsla,
    control_background: Hsla,
    text_background: Hsla,
    fill: Hsla,
    accent: Hsla,
    accent_pressed: Hsla,
    selection: Hsla,
    selected_label: Hsla,
    destructive: Hsla,
    destructive_pressed: Hsla,
    focus_ring: Hsla,
}

impl SystemColors {
    /// The colours of a window whose appearance is `scheme`, each as `system` reads it. A
    /// colour it has none for keeps its measured value alone.
    pub(crate) fn of(scheme: ColorScheme, system: impl Fn(SystemColor) -> Option<Hsla>) -> Self {
        let color = |name| system(name).unwrap_or_else(|| measured(name, scheme));
        Self {
            scheme,
            label: color(SystemColor::Label),
            secondary_label: color(SystemColor::SecondaryLabel),
            tertiary_label: color(SystemColor::TertiaryLabel),
            placeholder: color(SystemColor::Placeholder),
            link: color(SystemColor::Link),
            separator: color(SystemColor::Separator),
            window_background: color(SystemColor::WindowBackground),
            control_background: color(SystemColor::ControlBackground),
            text_background: color(SystemColor::TextBackground),
            fill: color(SystemColor::Fill),
            accent: color(SystemColor::Accent),
            accent_pressed: color(SystemColor::AccentPressed),
            selection: color(SystemColor::Selection),
            selected_label: color(SystemColor::SelectedLabel),
            destructive: color(SystemColor::Destructive),
            destructive_pressed: color(SystemColor::DestructivePressed),
            focus_ring: color(SystemColor::FocusRing),
        }
    }

    /// The measured colours: what a window draws where there is no `AppKit` to ask, and a
    /// renderer until its surface has asked.
    pub(crate) fn measured(scheme: ColorScheme) -> Self {
        Self::of(scheme, |_| None)
    }

    /// Which member of a colour pair the window draws.
    pub(crate) fn scheme(&self) -> ColorScheme {
        self.scheme
    }

    /// What the window draws for `name`.
    pub(crate) fn get(&self, name: SystemColor) -> Hsla {
        match name {
            SystemColor::Label => self.label,
            SystemColor::SecondaryLabel => self.secondary_label,
            SystemColor::TertiaryLabel => self.tertiary_label,
            SystemColor::Placeholder => self.placeholder,
            SystemColor::Link => self.link,
            SystemColor::Separator => self.separator,
            SystemColor::WindowBackground => self.window_background,
            SystemColor::ControlBackground => self.control_background,
            SystemColor::TextBackground => self.text_background,
            SystemColor::Fill => self.fill,
            SystemColor::Accent => self.accent,
            SystemColor::AccentPressed => self.accent_pressed,
            SystemColor::Selection => self.selection,
            SystemColor::SelectedLabel => self.selected_label,
            SystemColor::Destructive => self.destructive,
            SystemColor::DestructivePressed => self.destructive_pressed,
            SystemColor::FocusRing => self.focus_ring,
        }
    }
}

/// `name` as look-d's offscreen probe read it under `aqua` and `darkAqua` with the default
/// accent, macOS 27.2. Where an older probe of this crate or of `appkit-palette.ts` had the
/// number already, that one stands, so a name draws the same as what Dekto draws in that
/// colour itself.
fn measured(name: SystemColor, scheme: ColorScheme) -> Hsla {
    let ring = SelectionColors::FALLBACK.stepper.ring;
    let background = (LIGHT_WINDOW_BACKGROUND, DARK_WINDOW_BACKGROUND);
    let probed = |light, dark| (rgba(light).into(), rgba(dark).into());
    let (light, dark) = match name {
        SystemColor::Label => (TextInks::LIGHT.label, TextInks::DARK.label),
        SystemColor::SecondaryLabel => probed(0x0000_007f, 0xffff_ff8c),
        SystemColor::TertiaryLabel => probed(0x0000_0042, 0xffff_ff3f),
        SystemColor::Placeholder => (TextInks::LIGHT.placeholder, TextInks::DARK.placeholder),
        SystemColor::Link => probed(0x0068_daff, 0x419c_ffff),
        // The probe read Dark at 31/255; `SEPARATOR_DARK` is 25.
        SystemColor::Separator => probed(0x0000_001a, 0xffff_ff19),
        SystemColor::WindowBackground
        | SystemColor::ControlBackground
        | SystemColor::TextBackground => background,
        SystemColor::Fill => probed(0x0000_0014, 0xffff_ff14),
        SystemColor::Accent => probed(0x007a_ffff, 0x007a_ffff),
        SystemColor::AccentPressed => probed(0x005c_d7ff, 0x2ea8_ffff),
        SystemColor::Selection => probed(0x0064_e1ff, 0x0059_d1ff),
        SystemColor::SelectedLabel => probed(0xffff_ffff, 0xffff_ffff),
        SystemColor::Destructive => probed(0xff38_3cff, 0xff42_45ff),
        SystemColor::DestructivePressed => probed(0xd720_23ff, 0xff70_73ff),
        SystemColor::FocusRing => (ring, ring),
    };
    match scheme {
        ColorScheme::Light => light,
        ColorScheme::Dark => dark,
    }
}

#[cfg(target_os = "macos")]
pub(crate) mod native {
    use dekto_core::SystemColor;
    use objc2::rc::Retained;
    use objc2_app_kit::{NSColor, NSColorSystemEffect};

    /// The dynamic colour that `name` stands for, which resolves for the appearance that is
    /// current when it is converted. `None` on a macOS that does not have it.
    pub(crate) fn color(name: SystemColor) -> Option<Retained<NSColor>> {
        Some(match name {
            SystemColor::Label => NSColor::labelColor(),
            SystemColor::SecondaryLabel => NSColor::secondaryLabelColor(),
            SystemColor::TertiaryLabel => NSColor::tertiaryLabelColor(),
            SystemColor::Placeholder => NSColor::placeholderTextColor(),
            SystemColor::Link => NSColor::linkColor(),
            SystemColor::Separator => NSColor::separatorColor(),
            SystemColor::WindowBackground => NSColor::windowBackgroundColor(),
            SystemColor::ControlBackground => NSColor::controlBackgroundColor(),
            SystemColor::TextBackground => NSColor::textBackgroundColor(),
            // macOS 14 added the fill colours; an older system has no such selector.
            SystemColor::Fill => {
                return objc2::available!(macos = 14.0).then(NSColor::secondarySystemFillColor);
            }
            SystemColor::Accent => NSColor::controlAccentColor(),
            SystemColor::AccentPressed => {
                NSColor::controlAccentColor().colorWithSystemEffect(NSColorSystemEffect::Pressed)
            }
            SystemColor::Selection => NSColor::selectedContentBackgroundColor(),
            SystemColor::SelectedLabel => NSColor::alternateSelectedControlTextColor(),
            SystemColor::Destructive => NSColor::systemRedColor(),
            SystemColor::DestructivePressed => {
                NSColor::systemRedColor().colorWithSystemEffect(NSColorSystemEffect::Pressed)
            }
            SystemColor::FocusRing => NSColor::keyboardFocusIndicatorColor(),
        })
    }
}
