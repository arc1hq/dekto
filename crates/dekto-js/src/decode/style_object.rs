//! The `Style` object decoder: one fixed schema of wire keys, read in scan-list order.
use super::style_values::{
    align, align_content, align_self, border_style, cursor, direction, flex_wrap, font_family,
    font_numeric_spacing, font_style, font_weight, justify, overflow, position, text_align,
    text_decoration_line,
};
use super::{
    At, Atom, DecodeError, Decoder, Field, Keys, Persistent, Presence, Reason, fail, finite,
    nonnegative, number, text,
};
use dekto_core::{
    AspectRatio, Corners, Edges, MarginEdge, NonNegative, Opacity, Shadow, ShadowBlur,
    ShadowOffset, SignedLength, Style, TransitionDuration, TransitionEasing,
};
use rquickjs::Value;

impl Decoder<'_> {
    #[expect(clippy::too_many_lines, reason = "one fixed schema in scan-list order")]
    pub(super) fn style(&self, value: Value<'_>) -> Result<Style, DecodeError> {
        scan_list! {
            style {
                direction,
                justify,
                align,
                gap,
                padding,
                margin,
                width,
                height,
                min_width,
                min_height,
                max_width,
                max_height,
                basis,
                grow,
                shrink,
                border_width,
                border_radius,
                font_size,
                line_height,
                background,
                border_color,
                color,
                opacity,
                font_weight,
                font_family,
                text_align,
                overflow,
                cursor,
                transition_duration,
                transition_easing,
                position,
                inset,
                flex_wrap,
                align_self,
                aspect_ratio,
                align_content,
                row_gap,
                column_gap,
                font_style,
                text_decoration_line,
                text_decoration_color,
                font_numeric_spacing,
                border_style,
                shadow,
            }
        }

        let object = self.scanned(value, &style::keys(self.keys))?;
        Ok(Style {
            direction: object.optional(style::field::direction, direction)?,
            justify: object.optional(style::field::justify, justify)?,
            align: object.optional(style::field::align, align)?,
            gap: object.optional(style::field::gap, nonnegative)?,
            padding: object.optional(style::field::padding, |value| self.padding(value))?,
            margin: object.optional(style::field::margin, |value| self.margin(value))?,
            width: object.optional(style::field::width, |value| self.length(value))?,
            height: object.optional(style::field::height, |value| self.length(value))?,
            min_width: object.optional(style::field::min_width, |value| self.length(value))?,
            min_height: object.optional(style::field::min_height, |value| self.length(value))?,
            max_width: object.optional(style::field::max_width, |value| self.length(value))?,
            max_height: object.optional(style::field::max_height, |value| self.length(value))?,
            basis: object.optional(style::field::basis, |value| self.length(value))?,
            grow: object.optional(style::field::grow, nonnegative)?,
            shrink: object.optional(style::field::shrink, nonnegative)?,
            border_width: object.optional(style::field::border_width, |value| {
                self.sides(value).map(Edges::from)
            })?,
            border_radius: object.optional(style::field::border_radius, |value| {
                self.sides(value).map(Corners::from)
            })?,
            font_size: object.optional(style::field::font_size, nonnegative)?,
            line_height: object.optional(style::field::line_height, nonnegative)?,
            background: object.optional(style::field::background, |value| self.color(value))?,
            border_color: object.optional(style::field::border_color, |value| self.color(value))?,
            color: object.optional(style::field::color, |value| self.color(value))?,
            opacity: object.optional(style::field::opacity, opacity)?,
            font_weight: object.optional(style::field::font_weight, font_weight)?,
            font_family: object.optional(style::field::font_family, font_family)?,
            text_align: object.optional(style::field::text_align, text_align)?,
            overflow: object.optional(style::field::overflow, overflow)?,
            cursor: object.optional(style::field::cursor, cursor)?,
            transition_duration: object
                .optional(style::field::transition_duration, transition_duration)?,
            transition_easing: object
                .optional(style::field::transition_easing, transition_easing)?,
            position: object.optional(style::field::position, position)?,
            inset: object.optional(style::field::inset, |value| self.inset(value))?,
            flex_wrap: object.optional(style::field::flex_wrap, flex_wrap)?,
            align_self: object.optional(style::field::align_self, align_self)?,
            aspect_ratio: object.optional(style::field::aspect_ratio, aspect_ratio)?,
            align_content: object.optional(style::field::align_content, align_content)?,
            row_gap: object.optional(style::field::row_gap, nonnegative)?,
            column_gap: object.optional(style::field::column_gap, nonnegative)?,
            font_style: object.optional(style::field::font_style, font_style)?,
            text_decoration_line: object
                .optional(style::field::text_decoration_line, text_decoration_line)?,
            text_decoration_color: object
                .optional(style::field::text_decoration_color, |value| {
                    self.color(value)
                })?,
            font_numeric_spacing: object
                .optional(style::field::font_numeric_spacing, font_numeric_spacing)?,
            border_style: object.optional(style::field::border_style, border_style)?,
            shadow: object.optional(style::field::shadow, |value| self.shadow(value))?,
        })
    }

    /// A drop shadow: an object with exactly a colour, two signed offsets and a blur,
    /// each bounded by its `dekto_core` constant.
    fn shadow(&self, value: Value<'_>) -> Result<Shadow, DecodeError> {
        let keys = self.keys;
        let object = self.fields(
            value,
            &[&keys.color, &keys.offset_x, &keys.offset_y, &keys.blur],
        )?;
        let offset = |value| ShadowOffset::new(number(value)?).map_err(|error| fail(error.into()));
        let blur = |value| ShadowBlur::new(number(value)?).map_err(|error| fail(error.into()));
        Ok(Shadow {
            color: self.color(self.get(&object, &keys.color)?).field("color")?,
            offset_x: offset(self.get(&object, &keys.offset_x)?).field("offset_x")?,
            offset_y: offset(self.get(&object, &keys.offset_y)?).field("offset_y")?,
            blur: blur(self.get(&object, &keys.blur)?).field("blur")?,
        })
    }

    /// Border widths or corner radii: one nonnegative number for all four, or a tuple of
    /// four in wire order. Anything but an array keeps the number error a bare width has
    /// always reported.
    fn sides(&self, value: Value<'_>) -> Result<[NonNegative; 4], DecodeError> {
        if value.is_array() {
            self.tuple(value, nonnegative)
        } else {
            nonnegative(value).map(|all| [all; 4])
        }
    }

    fn padding(&self, value: Value<'_>) -> Result<Edges<NonNegative>, DecodeError> {
        self.tuple(value, nonnegative).map(Edges::from)
    }

    fn margin(&self, value: Value<'_>) -> Result<Edges<MarginEdge>, DecodeError> {
        self.tuple(value, margin_edge).map(Edges::from)
    }

    fn inset(&self, value: Value<'_>) -> Result<Edges<SignedLength>, DecodeError> {
        self.tuple(value, |edge| self.signed_length(edge))
            .map(Edges::from)
    }
}

/// A finite number of points or the exact string `"auto"`. A number costs one tag check
/// more than before; any other string is an unknown variant, and every other type keeps
/// the number error a margin edge has always reported.
fn margin_edge(value: Value<'_>) -> Result<MarginEdge, DecodeError> {
    if value.is_string() {
        return if text(value, 32)? == "auto" {
            Ok(MarginEdge::Auto)
        } else {
            Err(fail(Reason::UnknownVariant))
        };
    }
    finite(value).map(MarginEdge::Points)
}

fn opacity(value: Value<'_>) -> Result<Opacity, DecodeError> {
    Opacity::new(number(value)?).map_err(|error| fail(error.into()))
}

fn aspect_ratio(value: Value<'_>) -> Result<AspectRatio, DecodeError> {
    AspectRatio::new(number(value)?).map_err(|error| fail(error.into()))
}

fn transition_duration(value: Value<'_>) -> Result<TransitionDuration, DecodeError> {
    TransitionDuration::new(number(value)?).map_err(|error| fail(Reason::Range(error)))
}

fn transition_easing(value: Value<'_>) -> Result<TransitionEasing, DecodeError> {
    match text(value, 32)?.as_str() {
        "linear" => Ok(TransitionEasing::Linear),
        "ease_in" => Ok(TransitionEasing::EaseIn),
        "ease_out" => Ok(TransitionEasing::EaseOut),
        "ease_in_out" => Ok(TransitionEasing::EaseInOut),
        _ => Err(fail(Reason::UnknownVariant)),
    }
}
