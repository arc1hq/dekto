use gpui::{FontWeight, Hsla, TextAlign, rgba};
use tansy_core as core;

// Core validates finiteness and magnitude before values reach the renderer.
#[allow(clippy::cast_possible_truncation)] // f32 is GPUI's geometry representation.
pub(crate) fn number(value: f64) -> f32 {
    value as f32
}

pub(crate) fn color(value: core::Color) -> Hsla {
    rgba(u32::from_be_bytes(value.into())).into()
}

pub(crate) fn weight(value: Option<core::FontWeight>) -> FontWeight {
    match value {
        None | Some(core::FontWeight::Normal) => FontWeight::NORMAL,
        Some(core::FontWeight::Medium) => FontWeight::MEDIUM,
        Some(core::FontWeight::Bold) => FontWeight::BOLD,
    }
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

// Repeated legal percentages overflow f32 in Taffy's recursive layout. Preserve
// ordinary percentages, but stop multiplicative growth after a path reaches 2^24.
pub(crate) fn bounded_percentages(style: &core::Style, growth: f64) -> (core::Style, f64) {
    let mut result = style.clone();
    let mut next_growth = growth;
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
            if growth * factor > core::MAX_MAGNITUDE {
                *length = Some(core::Length::Percent(
                    core::NonNegative::new(100.0)
                        .unwrap_or_else(|_| unreachable!("100 is a valid percentage")),
                ));
            } else {
                next_growth = next_growth.max(growth * factor);
            }
        }
    }
    (result, next_growth)
}
