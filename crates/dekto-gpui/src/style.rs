use crate::fonts::SessionFonts;
use crate::system_colors::SystemColors;
use dekto_core as core;
use gpui::{
    BoxShadow, Font, FontFeatures, FontWeight, Hsla, Pixels, SharedString, StrikethroughStyle,
    TextAlign, UnderlineStyle, px, rgba,
};
use std::sync::{Arc, LazyLock};

#[expect(
    clippy::cast_possible_truncation,
    reason = "core validates finiteness and magnitude first; f32 is GPUI's geometry representation"
)]
pub(crate) fn number(value: f64) -> f32 {
    value as f32
}

pub(crate) fn color(value: core::Color) -> Hsla {
    rgba(u32::from_be_bytes(value.into())).into()
}

/// The colour a declared `value` draws in the window whose colours `system` are. A style's
/// is resolved when the style is applied or those colours change, so paint reads the
/// result. Paint itself resolves only what its out-of-line recorders draw for a few nodes:
/// a slider's parts, a split's dividers and a chevron's ink (HUE-1).
pub(crate) fn resolve(value: core::ColorValue, system: &SystemColors) -> Hsla {
    match value {
        core::ColorValue::Rgba(value) => color(value),
        core::ColorValue::Pair { light, dark } => color(match system.scheme() {
            core::ColorScheme::Light => light,
            core::ColorScheme::Dark => dark,
        }),
        core::ColorValue::System(name) => system.get(name),
    }
}

pub(crate) fn weight(value: Option<core::FontWeight>) -> FontWeight {
    match value {
        None | Some(core::FontWeight::Normal) => FontWeight::NORMAL,
        Some(core::FontWeight::Medium) => FontWeight::MEDIUM,
        Some(core::FontWeight::Semibold) => FontWeight::SEMIBOLD,
        Some(core::FontWeight::Bold) => FontWeight::BOLD,
    }
}

/// The family `NSFont.monospacedSystemFont` reports on macOS (SF Mono, in Regular,
/// Medium, Semibold and Bold). GPUI loads it by this name through font-kit; the public
/// "SF Mono" name is not installed system-wide, so Menlo is not needed as a stand-in.
pub(crate) const MONOSPACE_FAMILY: &str = ".AppleSystemUIFontMonospaced";

/// The GPUI font of a run: the system UI font, the monospaced one for `monospace`, or
/// for a declared family the verified face `fonts` picks for `weight` and `face`, named
/// by its face name and with that face's own weight and slant. A declared family with no
/// verified face, or one `fonts` does not hold, draws as `system` at the requested
/// weight and slant, so a name GPUI has not verified never reaches it. Tabular digits
/// when `spacing` names them. The generic families are static names and the tabular
/// features one shared list, so building their font allocates nothing; a face's font is
/// a clone of the one registration built. GPUI's text system caches the face it resolves
/// per `Font` (on macOS, one family load per feature list).
pub(crate) fn font(
    fonts: &SessionFonts,
    family: Option<core::FontFamily>,
    weight: Option<core::FontWeight>,
    face: Option<core::FontStyle>,
    spacing: Option<core::FontNumericSpacing>,
) -> Font {
    let features = match spacing {
        None | Some(core::FontNumericSpacing::Proportional) => FontFeatures::default(),
        Some(core::FontNumericSpacing::Tabular) => TABULAR.clone(),
    };
    if let Some(core::FontFamily::Named(name)) = family
        && let Some(chosen) = fonts.font(name, weight, face)
    {
        return Font {
            features,
            ..chosen.clone()
        };
    }
    let font = Font {
        weight: self::weight(weight),
        style: match face {
            None | Some(core::FontStyle::Normal) => gpui::FontStyle::Normal,
            Some(core::FontStyle::Italic) => gpui::FontStyle::Italic,
        },
        features,
        ..Font::default()
    };
    match family {
        Some(core::FontFamily::Generic(core::GenericFontFamily::Monospace)) => Font {
            family: SharedString::new_static(MONOSPACE_FAMILY),
            ..font
        },
        None
        | Some(
            core::FontFamily::Generic(core::GenericFontFamily::System) | core::FontFamily::Named(_),
        ) => font,
    }
}

/// Whether `font` is in the system UI font's family, which [`font`] gives text that
/// declares none.
pub(crate) fn is_system_ui(font: &Font) -> bool {
    font.family == Font::default().family
}

/// OpenType `tnum` on: every digit takes one advance. Built once, since `Font` is
/// cloned per run and GPUI hashes the list's contents, not its address.
pub(crate) static TABULAR: LazyLock<FontFeatures> =
    LazyLock::new(|| FontFeatures(Arc::new(vec![("tnum".into(), 1)])));

/// The font of one style's text: its family, weight, face and digit spacing, a declared
/// family's face chosen from `fonts` as [`font`] does.
pub(crate) fn font_of(fonts: &SessionFonts, style: &core::Style) -> Font {
    font(
        fonts,
        style.font_family,
        style.font_weight,
        style.font_style,
        style.font_numeric_spacing,
    )
}

/// Logical thickness of every declared underline and strikethrough. Native, not
/// declared, so no wire number sizes a stroke; GPUI snaps it to device pixels.
pub(crate) const DECORATION_THICKNESS: Pixels = px(1.0);

/// The strokes `line` declares, in `color`, or in the run's own colour when `None`
/// (GPUI resolves an absent stroke colour to the run's).
pub(crate) fn decorations(
    line: Option<core::TextDecorationLine>,
    color: Option<Hsla>,
) -> (Option<UnderlineStyle>, Option<StrikethroughStyle>) {
    use core::TextDecorationLine::{LineThrough, Underline, UnderlineLineThrough};
    let under = matches!(line, Some(Underline | UnderlineLineThrough));
    let through = matches!(line, Some(LineThrough | UnderlineLineThrough));
    (
        under.then_some(UnderlineStyle {
            thickness: DECORATION_THICKNESS,
            color,
            wavy: false,
        }),
        through.then_some(StrikethroughStyle {
            thickness: DECORATION_THICKNESS,
            color,
        }),
    )
}

/// The drop shadow GPUI's `div` paints for `shadow`, or `None` when its colour is
/// transparent and it draws nothing. `blur` is GPUI's `blur_radius` one to one: React
/// Native's `shadowRadius` is Core Animation's, and on screen the two blurs match to
/// within 0.2 pt of fitted σ at radii 6 and 12.
pub(crate) fn shadow(shadow: &core::Shadow) -> Option<BoxShadow> {
    (shadow.color.a > 0).then(|| BoxShadow {
        color: color(shadow.color),
        offset: gpui::point(
            px(number(shadow.offset_x.get())),
            px(number(shadow.offset_y.get())),
        ),
        blur_radius: px(number(shadow.blur.get())),
        spread_radius: Pixels::ZERO,
        inset: false,
    })
}

pub(crate) fn text_align(value: Option<core::TextAlign>) -> TextAlign {
    match value {
        None | Some(core::TextAlign::Start) => TextAlign::Left,
        Some(core::TextAlign::Center) => TextAlign::Center,
        Some(core::TextAlign::End) => TextAlign::Right,
    }
}

/// Protocol default text size in logical points.
pub(crate) const DEFAULT_FONT_SIZE: f64 = 14.0;

/// Protocol default line height as a multiple of the resolved font size.
pub(crate) const DEFAULT_LINE_HEIGHT: f32 = 1.2;

// Repeated legal percentages and aspect ratios overflow f32 in Taffy's recursive
// layout. Preserve ordinary ones, but stop multiplicative growth after a path reaches
// 2^24. A node passes on the product of every factor that can multiply a size through
// it, each counted as at least one: the larger of its two inset stretches, then its
// ratio, then its largest percentage. Each is admitted only while the product stays
// within the bound; past it, that axis's inset percentages become 0 %, the ratio is
// dropped and a percentage becomes 100 %. The product is conservative: it also counts
// factors that size different axes, and a ratio whose node declares both sizes.
pub(crate) fn bounded_percentages(style: &core::Style, growth: f64) -> (core::Style, f64) {
    let mut result = style.clone();
    let mut stretch: f64 = 1.0;
    let core::Style {
        position,
        inset,
        width,
        height,
        ..
    } = &mut result;
    if *position == Some(core::Position::Absolute)
        && let Some(inset) = inset
    {
        // An absolute box with both opposing insets and an auto size is stretched to the
        // containing block less both insets (Taffy 0.15.0 `compute/oof.rs`), so negative
        // percentages multiply its size by `1 - (start + end) / 100`.
        for (start, end, size) in [
            (&mut inset.left, &mut inset.right, *width),
            (&mut inset.top, &mut inset.bottom, *height),
        ] {
            let auto = matches!(size, None | Some(core::Length::Auto));
            let set = |edge: &core::SignedLength| !matches!(edge, core::SignedLength::Auto);
            if !(auto && set(start) && set(end)) {
                continue;
            }
            let factor = 1.0 - (inset_percent(*start) + inset_percent(*end)) / 100.0;
            if growth * factor > core::MAX_MAGNITUDE {
                for edge in [start, end] {
                    if matches!(edge, core::SignedLength::Percent(_)) {
                        *edge = core::SignedLength::Percent(
                            core::Finite::new(0.0)
                                .unwrap_or_else(|_| unreachable!("0 is a valid percentage")),
                        );
                    }
                }
            } else {
                stretch = stretch.max(factor);
            }
        }
    }
    let mut next_growth = growth * stretch;
    if let Some(ratio) = result.aspect_ratio {
        // A ratio sizes one axis from the other, multiplying a size by the ratio or by
        // its reciprocal, whichever axis it derives.
        let factor = ratio.get().max(ratio.get().recip());
        if next_growth * factor > core::MAX_MAGNITUDE {
            result.aspect_ratio = None;
        } else {
            next_growth *= factor;
        }
    }
    let mut share: f64 = 1.0;
    for length in [
        &mut result.width,
        &mut result.height,
        &mut result.min_width,
        &mut result.min_height,
        &mut result.max_width,
        &mut result.max_height,
        &mut result.basis,
    ] {
        if let Some(core::Length::Percent(value)) = length {
            let factor = value.get() / 100.0;
            if next_growth * factor > core::MAX_MAGNITUDE {
                *length = Some(core::Length::Percent(
                    core::NonNegative::new(100.0)
                        .unwrap_or_else(|_| unreachable!("100 is a valid percentage")),
                ));
            } else {
                share = share.max(factor);
            }
        }
    }
    (result, next_growth * share)
}

/// An inset's percentage; points add linearly, like margins, so they count as none.
fn inset_percent(edge: core::SignedLength) -> f64 {
    match edge {
        core::SignedLength::Percent(value) => value.get(),
        core::SignedLength::Points(_) | core::SignedLength::Auto => 0.0,
    }
}
