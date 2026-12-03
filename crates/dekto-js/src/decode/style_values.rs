//! Style fields whose wire value is one of a fixed set of names: each decoder reads at
//! most 32 bytes and reports any other string as an unknown variant.
use super::{DecodeError, Reason, fail, text};
use dekto_core::{
    Align, AlignContent, AlignSelf, BorderStyle, Cursor, Direction, FlexWrap, FontFamily,
    FontNumericSpacing, FontStyle, FontWeight, Justify, Overflow, Position, TextAlign,
    TextDecorationLine,
};
use rquickjs::Value;

pub(super) fn direction(value: Value<'_>) -> Result<Direction, DecodeError> {
    match text(value, 32)?.as_str() {
        "row" => Ok(Direction::Row),
        "column" => Ok(Direction::Column),
        _ => Err(fail(Reason::UnknownVariant)),
    }
}

pub(super) fn justify(value: Value<'_>) -> Result<Justify, DecodeError> {
    match text(value, 32)?.as_str() {
        "start" => Ok(Justify::Start),
        "center" => Ok(Justify::Center),
        "end" => Ok(Justify::End),
        "space_between" => Ok(Justify::SpaceBetween),
        "space_around" => Ok(Justify::SpaceAround),
        "space_evenly" => Ok(Justify::SpaceEvenly),
        _ => Err(fail(Reason::UnknownVariant)),
    }
}

pub(super) fn align(value: Value<'_>) -> Result<Align, DecodeError> {
    match text(value, 32)?.as_str() {
        "start" => Ok(Align::Start),
        "center" => Ok(Align::Center),
        "end" => Ok(Align::End),
        "stretch" => Ok(Align::Stretch),
        _ => Err(fail(Reason::UnknownVariant)),
    }
}

pub(super) fn flex_wrap(value: Value<'_>) -> Result<FlexWrap, DecodeError> {
    match text(value, 32)?.as_str() {
        "no_wrap" => Ok(FlexWrap::NoWrap),
        "wrap" => Ok(FlexWrap::Wrap),
        _ => Err(fail(Reason::UnknownVariant)),
    }
}

pub(super) fn align_content(value: Value<'_>) -> Result<AlignContent, DecodeError> {
    match text(value, 32)?.as_str() {
        "start" => Ok(AlignContent::Start),
        "center" => Ok(AlignContent::Center),
        "end" => Ok(AlignContent::End),
        "stretch" => Ok(AlignContent::Stretch),
        "space_between" => Ok(AlignContent::SpaceBetween),
        "space_around" => Ok(AlignContent::SpaceAround),
        "space_evenly" => Ok(AlignContent::SpaceEvenly),
        _ => Err(fail(Reason::UnknownVariant)),
    }
}

pub(super) fn align_self(value: Value<'_>) -> Result<AlignSelf, DecodeError> {
    match text(value, 32)?.as_str() {
        "auto" => Ok(AlignSelf::Auto),
        "start" => Ok(AlignSelf::Start),
        "center" => Ok(AlignSelf::Center),
        "end" => Ok(AlignSelf::End),
        "stretch" => Ok(AlignSelf::Stretch),
        _ => Err(fail(Reason::UnknownVariant)),
    }
}

pub(super) fn font_weight(value: Value<'_>) -> Result<FontWeight, DecodeError> {
    match text(value, 32)?.as_str() {
        "normal" => Ok(FontWeight::Normal),
        "medium" => Ok(FontWeight::Medium),
        "semibold" => Ok(FontWeight::Semibold),
        "bold" => Ok(FontWeight::Bold),
        _ => Err(fail(Reason::UnknownVariant)),
    }
}

pub(super) fn font_family(value: Value<'_>) -> Result<FontFamily, DecodeError> {
    match text(value, 32)?.as_str() {
        "system" => Ok(FontFamily::System),
        "monospace" => Ok(FontFamily::Monospace),
        _ => Err(fail(Reason::UnknownVariant)),
    }
}

pub(super) fn font_style(value: Value<'_>) -> Result<FontStyle, DecodeError> {
    match text(value, 32)?.as_str() {
        "normal" => Ok(FontStyle::Normal),
        "italic" => Ok(FontStyle::Italic),
        _ => Err(fail(Reason::UnknownVariant)),
    }
}

pub(super) fn font_numeric_spacing(value: Value<'_>) -> Result<FontNumericSpacing, DecodeError> {
    match text(value, 32)?.as_str() {
        "proportional" => Ok(FontNumericSpacing::Proportional),
        "tabular" => Ok(FontNumericSpacing::Tabular),
        _ => Err(fail(Reason::UnknownVariant)),
    }
}

pub(super) fn text_decoration_line(value: Value<'_>) -> Result<TextDecorationLine, DecodeError> {
    match text(value, 32)?.as_str() {
        "none" => Ok(TextDecorationLine::None),
        "underline" => Ok(TextDecorationLine::Underline),
        "line_through" => Ok(TextDecorationLine::LineThrough),
        "underline_line_through" => Ok(TextDecorationLine::UnderlineLineThrough),
        _ => Err(fail(Reason::UnknownVariant)),
    }
}

pub(super) fn position(value: Value<'_>) -> Result<Position, DecodeError> {
    match text(value, 32)?.as_str() {
        "relative" => Ok(Position::Relative),
        "absolute" => Ok(Position::Absolute),
        _ => Err(fail(Reason::UnknownVariant)),
    }
}

pub(super) fn overflow(value: Value<'_>) -> Result<Overflow, DecodeError> {
    match text(value, 32)?.as_str() {
        "visible" => Ok(Overflow::Visible),
        "hidden" => Ok(Overflow::Hidden),
        _ => Err(fail(Reason::UnknownVariant)),
    }
}

pub(super) fn cursor(value: Value<'_>) -> Result<Cursor, DecodeError> {
    match text(value, 32)?.as_str() {
        "default" => Ok(Cursor::Default),
        "pointer" => Ok(Cursor::Pointer),
        "text" => Ok(Cursor::Text),
        _ => Err(fail(Reason::UnknownVariant)),
    }
}

pub(super) fn text_align(value: Value<'_>) -> Result<TextAlign, DecodeError> {
    match text(value, 32)?.as_str() {
        "start" => Ok(TextAlign::Start),
        "center" => Ok(TextAlign::Center),
        "end" => Ok(TextAlign::End),
        _ => Err(fail(Reason::UnknownVariant)),
    }
}

pub(super) fn border_style(value: Value<'_>) -> Result<BorderStyle, DecodeError> {
    match text(value, 32)?.as_str() {
        "solid" => Ok(BorderStyle::Solid),
        "dashed" => Ok(BorderStyle::Dashed),
        _ => Err(fail(Reason::UnknownVariant)),
    }
}
