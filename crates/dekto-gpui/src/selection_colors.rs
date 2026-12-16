//! The system's selection, outline, default text, insertion point and window background
//! colours, and the insertion point's blink settings. They are resolved from the platform
//! only when a surface installs, when its window's effective appearance changes and when
//! the window becomes active (accent, contrast and caret settings change while another
//! app is in front), never from a render, layout or paint path; the non-blinking caret
//! setting is also re-read when the system reports its change. The renderer keeps the
//! result as plain values, including the appearance-specific sheet wash, that paint reads.
//! The colours an app may name ([`crate::system_colors`]) are read in the same moment.

use crate::application::Surface;
use crate::retained::CaretSettings;
use crate::system_colors::SystemColors;
use gpui::{App, Context, Hsla, Window};
use std::rc::Rc;

/// What one read of the system gives a window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct WindowColors {
    /// What paint and native chrome draw in of their own.
    pub(crate) selection: SelectionColors,
    /// What the colours that styles declare resolve by.
    pub(crate) system: SystemColors,
}

/// Selection backgrounds and outline foregrounds for one window's appearance.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SelectionColors {
    /// Sheet wash resolved on the same appearance lane as selection colours. In Dark it is
    /// grey 20 at 0.6, which takes the window's 30 to 24, as `AppKit`'s does (hue-11c).
    pub(crate) sheet_backdrop: Hsla,
    /// Behind a selection in the control that takes keys in the active window.
    pub(crate) active: Hsla,
    /// Behind a selection whose control or window does not take keys.
    pub(crate) inactive: Hsla,
    /// Emphasized table and outline row background.
    pub(crate) content_active: Hsla,
    /// Unemphasized table and outline row background.
    pub(crate) content_inactive: Hsla,
    /// Disclosure foreground on ordinary and unemphasized rows.
    pub(crate) secondary_label: Hsla,
    /// Disclosure foreground on emphasized selected rows.
    pub(crate) alternate_selected_text: Hsla,
    /// Native Stepper chrome for this appearance.
    pub(crate) stepper: StepperColors,
    /// Alternating table row backgrounds for this appearance.
    pub(crate) stripes: StripeColors,
    /// Inks of text that declares no colour (v51).
    pub(crate) ink: TextInks,
    /// `NSColor.textInsertionPointColor`, alpha kept: the caret of an editable
    /// `TextInput`, whatever colour its text declares (CARET-1).
    pub(crate) insertion_point: Hsla,
    /// `NSColor.windowBackgroundColor`, alpha kept: the surface fill of a window whose
    /// options set no background (DARK-TEXT-2), so it flips with `ink` in one refresh.
    pub(crate) window_background: Hsla,
}

/// CARET-1's offscreen probe of `NSColor.textInsertionPointColor` with the default
/// accent, macOS 26: sRGB (0, 122, 255) opaque under `aqua`, `darkAqua` and both
/// high-contrast forms, so one fallback serves every appearance. The ink before display
/// colour management: CUA-7 captured the caret on screen as about (52, 120, 246).
/// Hue 449/765 is (4 - 122/255) / 6.
pub(crate) const INSERTION_POINT: Hsla = Hsla {
    h: 449.0 / 765.0,
    s: 1.0,
    l: 0.5,
    a: 1.0,
};

/// DARK-TEXT-1's offscreen probe of `windowBackgroundColor`: 255 under `aqua`.
pub(crate) const LIGHT_WINDOW_BACKGROUND: Hsla = grey(1.0);

/// The same probe under `darkAqua`: 30.
pub(crate) const DARK_WINDOW_BACKGROUND: Hsla = grey(30.0 / 255.0);

/// The inks native draws text in when neither the text nor an ancestor Text declares a
/// colour (protocol v51), so unset text follows the window's appearance as `AppKit`
/// labels and fields do. An explicit colour, black included, never reads these.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct TextInks {
    /// `NSColor.labelColor`, alpha kept: the root of an unset Text chain, and a
    /// `TextInput`'s value and marked-text underline (an editable input's caret takes
    /// `SelectionColors::insertion_point`). On screen an editable `NSTextField` draws
    /// its value in this ink, not in the opaque `textColor` (CUA-6).
    pub(crate) label: Hsla,
    /// `NSColor.placeholderTextColor`, alpha kept: the placeholder of a `TextInput`
    /// whose style declares no colour.
    pub(crate) placeholder: Hsla,
}

impl TextInks {
    /// DARK-TEXT-1's offscreen probe of `aqua` (and of the high-contrast `aqua`, which
    /// read the same): label black at 216/255. The placeholder keeps the pre-v51 Light
    /// fallback, black at 0.5; the probe's 127/255 differs by less than one level.
    pub(crate) const LIGHT: Self = Self {
        label: Hsla {
            h: 0.0,
            s: 0.0,
            l: 0.0,
            a: 216.0 / 255.0,
        },
        placeholder: Hsla {
            h: 0.0,
            s: 0.0,
            l: 0.0,
            a: 0.5,
        },
    };

    /// The same probe of `darkAqua` (and its high-contrast form): label white at
    /// 216/255, placeholder white at 140/255 (154 on the window's 30, as CUA-6 read
    /// `AppKit`'s placeholder on screen).
    pub(crate) const DARK: Self = Self {
        label: Hsla {
            h: 0.0,
            s: 0.0,
            l: 1.0,
            a: 216.0 / 255.0,
        },
        placeholder: Hsla {
            h: 0.0,
            s: 0.0,
            l: 1.0,
            a: 140.0 / 255.0,
        },
    };
}

/// Alternating row backgrounds of a table body (TB-4), both opaque, so a table on a
/// container of another colour still matches `AppKit`, which draws them over the
/// table's own background.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct StripeColors {
    /// Rows at an even visible rank, the first row included.
    pub(crate) even: Hsla,
    /// Rows at an odd visible rank.
    pub(crate) odd: Hsla,
}

impl StripeColors {
    /// TB-0's on-screen inset `NSTableView` at 2x: Light #FFFFFF / RGB(244,245,245).
    const LIGHT: Self = Self {
        even: grey(1.0),
        // RGB(244,245,245) as GPUI converts it: hue 3/6, saturation 1/21, lightness 489/510.
        odd: Hsla {
            h: 0.5,
            s: 1.0 / 21.0,
            l: 489.0 / 510.0,
            a: 1.0,
        },
    };

    /// TB-0's Dark samples: RGB(30,30,30) / RGB(41,41,41).
    const DARK: Self = Self {
        even: grey(30.0 / 255.0),
        odd: grey(41.0 / 255.0),
    };

    /// The pair `NSColor.alternatingContentBackgroundColors` resolved, with the odd
    /// member composited over the even one: Dark's odd member is white at 4.7%, which
    /// `AppKit` draws over the table's even background, not over whatever is behind
    /// the table. `None` when either member failed to convert.
    pub(crate) fn from_system(even: Option<Hsla>, odd: Option<Hsla>) -> Option<Self> {
        let (even, odd) = (even?, odd?);
        Some(Self {
            even,
            odd: even.blend(odd),
        })
    }
}

/// Stepper chrome. The face, pressed and ink members are raw sRGB samples of an on-screen
/// `NSStepper` at 2x (ST-0 probe, `sizeToFit` 20x26 pt), and the disabled members of the
/// ST-7 probe's disabled captures, chosen by appearance; `AppKit` exposes no dynamic colour
/// for them. The ring is the platform's keyboard focus colour.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct StepperColors {
    /// Control face: Light #ECECEC, Dark #2F2F2F.
    pub(crate) face: Hsla,
    /// Pressed half and the idle divider line: Light #D5D5D5, Dark #434343.
    pub(crate) pressed: Hsla,
    /// Chevron ink: Light #242424, Dark #DFDFDF.
    pub(crate) ink: Hsla,
    /// Face of a disabled control, and of an arrow's half that cannot act at a
    /// non-wrapping bound: Light #F5F5F5, Dark #262626. `AppKit` draws a lighter face,
    /// not a translucent one.
    pub(crate) disabled_face: Hsla,
    /// Idle divider line where it crosses a disabled or unavailable half: Light #DDDDDD,
    /// Dark #3B3B3B.
    pub(crate) disabled_divider: Hsla,
    /// Chevron ink of a disabled or unavailable arrow: Light #B6B6B6, Dark #5C5C5C.
    pub(crate) disabled_ink: Hsla,
    /// Chevron ink of an enabled arrow while the window is inactive (CUA-3 C3-3,
    /// CUA-4 C4-1): Light 118, Dark 161. On screen the first-responder `NSDatePicker`
    /// and `NSStepper` at both sizes go 36 → 118 in Light and 223 → 161 in Dark when
    /// their window resigns key; the offscreen probe drew 118 and 162.
    pub(crate) inactive_ink: Hsla,
    /// `NSColor.keyboardFocusIndicatorColor`, alpha kept.
    pub(crate) ring: Hsla,
    /// A date field's text-area bezel fill (CUA-2 captures, DP-FIX-1): Light 255 over
    /// a white window, Dark 30.
    pub(crate) bezel: Hsla,
    /// The date bezel's 1 pt border: Light 243, Dark 40.
    pub(crate) bezel_border: Hsla,
}

/// An opaque grey of `lightness`, which for a grey equals each sRGB channel.
const fn grey(lightness: f32) -> Hsla {
    Hsla {
        h: 0.0,
        s: 0.0,
        l: lightness,
        a: 1.0,
    }
}

impl StepperColors {
    /// Light chrome with a ring that composites over white to the probe's measured
    /// #95B3F6 at alpha 0.5.
    const LIGHT: Self = Self {
        face: grey(236.0 / 255.0),
        pressed: grey(213.0 / 255.0),
        ink: grey(36.0 / 255.0),
        disabled_face: grey(245.0 / 255.0),
        disabled_divider: grey(221.0 / 255.0),
        disabled_ink: grey(182.0 / 255.0),
        inactive_ink: grey(118.0 / 255.0),
        ring: Hsla {
            h: 0.61512,
            s: 0.84348,
            l: 0.54902,
            a: 0.5,
        },
        bezel: grey(1.0),
        bezel_border: grey(243.0 / 255.0),
    };

    /// Dark chrome; `with_appearance` keeps the ring the platform resolved.
    const DARK: Self = Self {
        face: grey(47.0 / 255.0),
        pressed: grey(67.0 / 255.0),
        ink: grey(223.0 / 255.0),
        disabled_face: grey(38.0 / 255.0),
        disabled_divider: grey(59.0 / 255.0),
        disabled_ink: grey(92.0 / 255.0),
        inactive_ink: grey(161.0 / 255.0),
        bezel: grey(30.0 / 255.0),
        bezel_border: grey(40.0 / 255.0),
        ..Self::LIGHT
    };
}

/// The translucent blue drawn without a system colour: on platforms other than macOS,
/// in GPUI's test window, which has no `AppKit` view, and for a colour that failed to
/// convert.
const FALLBACK: Hsla = Hsla {
    h: 0.58,
    s: 0.9,
    l: 0.55,
    a: 0.35,
};

impl SelectionColors {
    /// Blue selection backgrounds, grey ordinary and white selected chevrons.
    pub(crate) const FALLBACK: Self = Self {
        sheet_backdrop: Hsla {
            h: 0.0,
            s: 0.0,
            l: 2.0 / 3.0,
            a: 0.6,
        },
        active: FALLBACK,
        inactive: FALLBACK,
        content_active: FALLBACK,
        content_inactive: FALLBACK,
        secondary_label: Hsla {
            h: 0.0,
            s: 0.0,
            l: 0.55,
            a: 1.0,
        },
        alternate_selected_text: Hsla {
            h: 0.0,
            s: 0.0,
            l: 1.0,
            a: 1.0,
        },
        stepper: StepperColors::LIGHT,
        stripes: StripeColors::LIGHT,
        ink: TextInks::LIGHT,
        insertion_point: INSERTION_POINT,
        window_background: LIGHT_WINDOW_BACKGROUND,
    };

    /// Fits SH-7b's Dark dim while keeping the measured Light wash exact, and picks
    /// the measured Stepper chrome, stripe, text ink and window background fallbacks
    /// of the appearance.
    pub(crate) fn with_appearance(mut self, appearance: gpui::WindowAppearance) -> Self {
        let dark = matches!(
            appearance,
            gpui::WindowAppearance::Dark | gpui::WindowAppearance::VibrantDark
        );
        self.stepper = StepperColors {
            ring: self.stepper.ring,
            ..if dark {
                StepperColors::DARK
            } else {
                StepperColors::LIGHT
            }
        };
        self.stripes = if dark {
            StripeColors::DARK
        } else {
            StripeColors::LIGHT
        };
        self.ink = if dark {
            TextInks::DARK
        } else {
            TextInks::LIGHT
        };
        self.window_background = if dark {
            DARK_WINDOW_BACKGROUND
        } else {
            LIGHT_WINDOW_BACKGROUND
        };
        self.sheet_backdrop = if dark {
            Hsla {
                h: 0.0,
                s: 0.0,
                l: 20.0 / 255.0,
                a: 0.6,
            }
        } else {
            Self::FALLBACK.sheet_backdrop
        };
        self
    }

    /// The Stepper focus ring from the platform, keeping the fallback when it failed.
    #[cfg_attr(
        not(target_os = "macos"),
        allow(dead_code, reason = "only `AppKit` resolves one")
    )]
    fn with_focus_ring(mut self, ring: Option<Hsla>) -> Self {
        if let Some(ring) = ring {
            self.stepper.ring = ring;
        }
        self
    }

    /// The system stripe pair, keeping the appearance's measured pair when it failed.
    #[cfg_attr(
        not(target_os = "macos"),
        allow(dead_code, reason = "only `AppKit` resolves one")
    )]
    fn with_stripes(mut self, stripes: Option<StripeColors>) -> Self {
        if let Some(stripes) = stripes {
            self.stripes = stripes;
        }
        self
    }

    /// The system text inks, keeping the appearance's measured member for each one that
    /// failed to convert.
    #[cfg_attr(
        not(target_os = "macos"),
        allow(dead_code, reason = "only `AppKit` resolves them")
    )]
    fn with_text_inks(mut self, label: Option<Hsla>, placeholder: Option<Hsla>) -> Self {
        if let Some(label) = label {
            self.ink.label = label;
        }
        if let Some(placeholder) = placeholder {
            self.ink.placeholder = placeholder;
        }
        self
    }

    /// The system insertion point colour, keeping the measured one when it failed to
    /// convert or the system predates it (macOS 14).
    #[cfg_attr(
        not(target_os = "macos"),
        allow(dead_code, reason = "only `AppKit` resolves one")
    )]
    fn with_insertion_point(mut self, insertion_point: Option<Hsla>) -> Self {
        if let Some(insertion_point) = insertion_point {
            self.insertion_point = insertion_point;
        }
        self
    }

    /// The system window background, keeping the appearance's measured value when it
    /// failed to convert.
    #[cfg_attr(
        not(target_os = "macos"),
        allow(dead_code, reason = "only `AppKit` resolves one")
    )]
    fn with_window_background(mut self, background: Option<Hsla>) -> Self {
        if let Some(background) = background {
            self.window_background = background;
        }
        self
    }

    /// Falls back each member alone, so one failed conversion never keeps a stale or
    /// substituted value for the other.
    fn resolved(
        active: Option<Hsla>,
        inactive: Option<Hsla>,
        content_active: Option<Hsla>,
        content_inactive: Option<Hsla>,
        secondary_label: Option<Hsla>,
        alternate_selected_text: Option<Hsla>,
    ) -> Self {
        Self {
            sheet_backdrop: Self::FALLBACK.sheet_backdrop,
            active: active.unwrap_or(FALLBACK),
            inactive: inactive.unwrap_or(FALLBACK),
            content_active: content_active.unwrap_or(Self::FALLBACK.content_active),
            content_inactive: content_inactive.unwrap_or(Self::FALLBACK.content_inactive),
            secondary_label: secondary_label.unwrap_or(Self::FALLBACK.secondary_label),
            alternate_selected_text: alternate_selected_text
                .unwrap_or(Self::FALLBACK.alternate_selected_text),
            stepper: StepperColors::LIGHT,
            stripes: StripeColors::LIGHT,
            ink: TextInks::LIGHT,
            insertion_point: INSERTION_POINT,
            window_background: LIGHT_WINDOW_BACKGROUND,
        }
    }
}

/// An sRGB colour from platform components, alpha preserved. `None` when a component is
/// not finite; finite components outside `[0, 1]` (extended-range colours) are clamped.
fn srgb(red: f64, green: f64, blue: f64, alpha: f64) -> Option<Hsla> {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "clamped to [0, 1] first, where f32 loses only precision below what a display shows"
    )]
    let channel = |value: f64| value.is_finite().then(|| value.clamp(0.0, 1.0) as f32);
    Some(
        gpui::Rgba {
            r: channel(red)?,
            g: channel(green)?,
            b: channel(blue)?,
            a: channel(alpha)?,
        }
        .into(),
    )
}

/// Resolves a window's colours under its effective appearance
/// ([`crate::appearance::effective`]), which picks the measured fallbacks and the member of
/// a colour pair. Called only outside render, layout and paint.
pub(crate) type Reader = Rc<dyn Fn(&Window, gpui::WindowAppearance) -> WindowColors>;

/// The reader a new surface resolves with: the platform's, or a test's replacement.
pub(crate) fn reader(cx: &App) -> Reader {
    #[cfg(test)]
    if let Some(TestReader(reader)) = cx.try_global::<TestReader>() {
        return crate::tests::support::with_system_colors(reader.clone(), cx);
    }
    #[cfg(not(test))]
    let _ = cx;
    Rc::new(platform)
}

/// Replaces the platform reader for every surface created while it is set. The system
/// colours are the measured ones, unless the test replaces those as well.
#[cfg(test)]
pub(crate) struct TestReader(pub(crate) crate::tests::support::SelectionReader);

#[cfg(test)]
impl gpui::Global for TestReader {}

#[cfg(target_os = "macos")]
use native::read as platform;

#[cfg(not(target_os = "macos"))]
fn platform(_window: &Window, appearance: gpui::WindowAppearance) -> WindowColors {
    WindowColors {
        selection: SelectionColors::FALLBACK.with_appearance(appearance),
        system: SystemColors::measured(crate::appearance::scheme(appearance)),
    }
}

#[cfg(target_os = "macos")]
mod native {
    use super::{SelectionColors, StripeColors, SystemColors, WindowColors, srgb};
    use objc2_app_kit::{NSAppearance, NSAppearanceCustomization, NSColor, NSColorSpace};
    use std::cell::Cell;

    /// Resolves `window`'s colours under its effective appearance, which carries light or
    /// dark, Increase Contrast and the accent colour. `appearance`, the effective one,
    /// picks the measured fallbacks.
    pub(super) fn read(window: &gpui::Window, appearance: gpui::WindowAppearance) -> WindowColors {
        let Some(native) = crate::appkit::native_window(window) else {
            return WindowColors {
                selection: SelectionColors::FALLBACK,
                system: SystemColors::measured(crate::appearance::scheme(appearance)),
            };
        };
        under(&native.window.effectiveAppearance(), appearance)
    }

    /// Resolves all eleven dynamic colours of the selection look, the alternating content
    /// background pair and the system colours an app may name under `native`, which is
    /// `appearance` to GPUI. A dynamic colour is converted inside that scope: outside it,
    /// it resolves for whatever appearance is current instead.
    pub(super) fn under(native: &NSAppearance, appearance: gpui::WindowAppearance) -> WindowColors {
        let scheme = crate::appearance::scheme(appearance);
        let resolved = Cell::new(None);
        let block = block2::StackBlock::new(|| {
            let space = NSColorSpace::sRGBColorSpace();
            let convert = |color: &NSColor| {
                let rgb = color.colorUsingColorSpace(&space)?;
                srgb(
                    rgb.redComponent(),
                    rgb.greenComponent(),
                    rgb.blueComponent(),
                    rgb.alphaComponent(),
                )
            };
            let alternating = NSColor::alternatingContentBackgroundColors();
            // AppKit cycles through every member; only a pair has the measured meaning.
            let stripes = (alternating.count() == 2)
                .then(|| {
                    StripeColors::from_system(
                        alternating.firstObject().and_then(|color| convert(&color)),
                        alternating.lastObject().and_then(|color| convert(&color)),
                    )
                })
                .flatten();
            let inks = (
                convert(&NSColor::labelColor()),
                convert(&NSColor::placeholderTextColor()),
            );
            let window_background = convert(&NSColor::windowBackgroundColor());
            // macOS 14 added the colour; an older system has no such selector.
            let insertion_point = objc2::available!(macos = 14.0)
                .then(|| convert(&NSColor::textInsertionPointColor()))
                .flatten();
            let system = SystemColors::of(scheme, |name| {
                convert(&*crate::system_colors::native::color(name)?)
            });
            resolved.set(Some((
                SelectionColors::resolved(
                    convert(&NSColor::selectedTextBackgroundColor()),
                    convert(&NSColor::unemphasizedSelectedTextBackgroundColor()),
                    convert(&NSColor::selectedContentBackgroundColor()),
                    convert(&NSColor::unemphasizedSelectedContentBackgroundColor()),
                    convert(&NSColor::secondaryLabelColor()),
                    convert(&NSColor::alternateSelectedControlTextColor()),
                )
                .with_focus_ring(convert(&NSColor::keyboardFocusIndicatorColor())),
                stripes,
                inks,
                window_background,
                insertion_point,
                system,
            )));
        });
        native.performAsCurrentDrawingAppearance(&block);
        // AppKit runs the block before returning; the fallback covers a platform
        // that did not, rather than trusting it.
        let (colors, stripes, (label, placeholder), window_background, insertion_point, system) =
            resolved.get().unwrap_or((
                SelectionColors::FALLBACK,
                None,
                (None, None),
                None,
                None,
                SystemColors::measured(scheme),
            ));
        // The system members replace the measured fallbacks `with_appearance` picks.
        WindowColors {
            selection: colors
                .with_appearance(appearance)
                .with_stripes(stripes)
                .with_text_inks(label, placeholder)
                .with_window_background(window_background)
                .with_insertion_point(insertion_point),
            system,
        }
    }
}

/// Resolves the insertion point's blink settings. Called only outside render, layout and
/// paint.
pub(crate) type CaretReader = Rc<dyn Fn() -> CaretSettings>;

/// The caret reader a surface in `window` resolves with: the platform's for a window with
/// an `AppKit` view, otherwise `AppKit`'s defaults (GPUI's test window, so tests of other
/// crates never read the user's real settings), or in this crate's tests a test's
/// replacement.
pub(crate) fn caret_reader(window: &Window, cx: &App) -> CaretReader {
    #[cfg(test)]
    {
        let _ = window;
        cx.try_global::<TestCaretReader>().map_or_else(
            || Rc::new(|| CaretSettings::DEFAULT) as CaretReader,
            |TestCaretReader(reader)| reader.clone(),
        )
    }
    #[cfg(all(target_os = "macos", not(test)))]
    {
        let _ = cx;
        if crate::appkit::native_window(window).is_some() {
            Rc::new(platform_caret)
        } else {
            Rc::new(|| CaretSettings::DEFAULT)
        }
    }
    #[cfg(all(not(target_os = "macos"), not(test)))]
    {
        let _ = (window, cx);
        Rc::new(|| CaretSettings::DEFAULT)
    }
}

/// Replaces the caret reader for every surface created while it is set.
#[cfg(test)]
pub(crate) struct TestCaretReader(pub(crate) CaretReader);

#[cfg(test)]
impl gpui::Global for TestCaretReader {}

/// `NSTextInsertionPointBlinkPeriodOn` and `…Off` through `NSUserDefaults`, whose search
/// list puts launch arguments before the app's domain and the global domain as `AppKit`
/// reads them, and the non-blinking accessibility setting.
#[cfg(all(target_os = "macos", not(test)))]
fn platform_caret() -> CaretSettings {
    use objc2_foundation::{NSUserDefaults, ns_string};
    let defaults = NSUserDefaults::standardUserDefaults();
    CaretSettings {
        periods: crate::retained::BlinkPeriods::from_milliseconds(
            defaults.doubleForKey(ns_string!("NSTextInsertionPointBlinkPeriodOn")),
            defaults.doubleForKey(ns_string!("NSTextInsertionPointBlinkPeriodOff")),
        ),
        steady: crate::non_blinking::prefers_non_blinking(),
    }
}

/// What a surface keeps to re-resolve its colours and caret settings, until its window
/// closes.
pub(crate) struct Controller {
    reader: Reader,
    caret: CaretReader,
    _subscriptions: [gpui::Subscription; 2],
    /// Re-reads the caret settings for each message on the change channel.
    _caret_changes: gpui::Task<()>,
    /// Posts the system's non-blinking setting changes on that channel; `None` before
    /// macOS 15. Dropped before the task, so no post outlives its receiver's purpose.
    #[cfg(all(target_os = "macos", not(test)))]
    _observer: Option<crate::non_blinking::Observer>,
    /// The change channel's sender, so tests post what the system would.
    #[cfg(test)]
    pub(crate) caret_changes: async_channel::Sender<()>,
}

impl Surface {
    /// Resolves the colours and caret settings before the first frame, re-resolves them
    /// on every appearance change of `window`, independently of environment delivery,
    /// and re-reads the caret settings when the system reports a change of the
    /// non-blinking setting.
    pub(crate) fn install_selection_colors(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let read = reader(cx);
        let appearance = crate::appearance::effective(cx);
        self.renderer
            .set_selection_colors(self.tree(cx), &read(window, appearance));
        self.renderer.set_tooltip_appearance(appearance);
        let caret = caret_reader(window, cx);
        self.renderer.set_caret_settings(caret());
        let appearance = cx.observe_window_appearance(window, |surface, window, cx| {
            surface.refresh_selection_colors(window, cx);
        });
        let surface = cx.weak_entity();
        let id = window.window_handle().window_id();
        let closed = cx.on_window_closed(move |cx, closed| {
            // Fires for every window; only this surface's own close ends its colours.
            if closed == id {
                let _ = surface.update(cx, |surface, _| surface.selection_colors = None);
            }
        });
        let (changes, notifications) = async_channel::bounded(1);
        let caret_changes = caret_changes::watch(notifications, cx);
        #[cfg(all(target_os = "macos", not(test)))]
        let observer = crate::non_blinking::observe(
            objc2_foundation::NSNotificationCenter::defaultCenter(),
            changes,
        );
        #[cfg(all(not(target_os = "macos"), not(test)))]
        drop(changes);
        self.selection_colors = Some(Controller {
            reader: read,
            caret,
            _subscriptions: [appearance, closed],
            _caret_changes: caret_changes,
            #[cfg(all(target_os = "macos", not(test)))]
            _observer: observer,
            #[cfg(test)]
            caret_changes: changes,
        });
    }

    /// Re-resolves the colours and caret settings and redraws only when they changed.
    /// Nothing to do once the window has closed.
    pub(crate) fn refresh_selection_colors(&mut self, window: &Window, cx: &mut Context<Self>) {
        let appearance = crate::appearance::effective(cx);
        let Some(controller) = &self.selection_colors else {
            return;
        };
        let colors = self.renderer.set_selection_colors(
            &self.core.read(cx).tree,
            &(controller.reader)(window, appearance),
        );
        let tooltip = self.renderer.set_tooltip_appearance(appearance);
        let caret = self.renderer.set_caret_settings((controller.caret)());
        if colors || tooltip || caret {
            cx.notify();
        }
    }

    /// Re-reads the caret settings alone, as the non-blinking change notification asks,
    /// and redraws only when they changed.
    fn refresh_caret_settings(&mut self, cx: &mut Context<Self>) {
        let Some(controller) = &self.selection_colors else {
            return;
        };
        if self.renderer.set_caret_settings((controller.caret)()) {
            cx.notify();
        }
    }
}

/// The task that re-reads the caret settings. It lives in its own module because of
/// codegen, not structure (PF-3, `docs/decisions/PF-3.md`): spawned inline
/// in `install_selection_colors`, it regrouped the crate's codegen units and cost
/// `paint::drain` a register-allocation draw, about 5% of a focus frame.
mod caret_changes {
    use crate::application::Surface;
    use gpui::Context;

    /// Re-reads the caret settings for each message on `notifications`, until the surface
    /// is gone.
    pub(super) fn watch(
        notifications: async_channel::Receiver<()>,
        cx: &mut Context<Surface>,
    ) -> gpui::Task<()> {
        cx.spawn(async move |surface, cx| {
            while notifications.recv().await.is_ok() {
                if surface.update(cx, Surface::refresh_caret_settings).is_err() {
                    break;
                }
            }
        })
    }
}

#[cfg(test)]
#[path = "tests/selection_colors.rs"]
mod tests;
