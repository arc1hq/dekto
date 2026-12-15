//! The `Style` object decoder: one fixed schema of wire keys, read in scan-list order,
//! and the lengths its keys hold.
use super::{
    Atom, DecodeError, Decoder, Field, Keys, Persistent, Presence, Reason, fail, finite,
    nonnegative, number, text, variant,
};
use dekto_core::{
    Align, AlignContent, AlignSelf, AspectRatio, BorderStyle, Corners, Cursor, Direction, Edges,
    FamilyName, FlexWrap, FontFamily, FontNumericSpacing, FontStyle, FontWeight, GenericFontFamily,
    Justify, Length, MAX_FONT_FAMILY_BYTES, MarginEdge, NonNegative, Opacity, Overflow, Position,
    Shadow, ShadowBlur, ShadowOffset, SignedLength, Style, TextAlign, TextDecorationLine,
    TransitionDuration, TransitionEasing, WireEnum,
};
use rquickjs::Value;

// A length: `"auto"` or an object with exactly one of these keys.
scan_list! { length { points, percent } }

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
            direction: object.optional(style::field::direction, variant::<Direction, 32>)?,
            justify: object.optional(style::field::justify, variant::<Justify, 32>)?,
            align: object.optional(style::field::align, variant::<Align, 32>)?,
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
            background: object
                .optional(style::field::background, |value| self.color_value(value))?,
            border_color: object
                .optional(style::field::border_color, |value| self.color_value(value))?,
            color: object.optional(style::field::color, |value| self.color_value(value))?,
            opacity: object.optional(style::field::opacity, opacity)?,
            font_weight: object.optional(style::field::font_weight, variant::<FontWeight, 32>)?,
            font_family: object
                .optional(style::field::font_family, |value| self.font_family(value))?,
            text_align: object.optional(style::field::text_align, variant::<TextAlign, 32>)?,
            overflow: object.optional(style::field::overflow, variant::<Overflow, 32>)?,
            cursor: object.optional(style::field::cursor, variant::<Cursor, 32>)?,
            transition_duration: object
                .optional(style::field::transition_duration, transition_duration)?,
            transition_easing: object.optional(
                style::field::transition_easing,
                variant::<TransitionEasing, 32>,
            )?,
            position: object.optional(style::field::position, variant::<Position, 32>)?,
            inset: object.optional(style::field::inset, |value| self.inset(value))?,
            flex_wrap: object.optional(style::field::flex_wrap, variant::<FlexWrap, 32>)?,
            align_self: object.optional(style::field::align_self, variant::<AlignSelf, 32>)?,
            aspect_ratio: object.optional(style::field::aspect_ratio, aspect_ratio)?,
            align_content: object
                .optional(style::field::align_content, variant::<AlignContent, 32>)?,
            row_gap: object.optional(style::field::row_gap, nonnegative)?,
            column_gap: object.optional(style::field::column_gap, nonnegative)?,
            font_style: object.optional(style::field::font_style, variant::<FontStyle, 32>)?,
            text_decoration_line: object.optional(
                style::field::text_decoration_line,
                variant::<TextDecorationLine, 32>,
            )?,
            text_decoration_color: object
                .optional(style::field::text_decoration_color, |value| {
                    self.color_value(value)
                })?,
            font_numeric_spacing: object.optional(
                style::field::font_numeric_spacing,
                variant::<FontNumericSpacing, 32>,
            )?,
            border_style: object
                .optional(style::field::border_style, variant::<BorderStyle, 32>)?,
            shadow: object.optional(style::field::shadow, |value| self.shadow(value))?,
        })
    }

    /// A drop shadow: an object with exactly a colour, two signed offsets and a blur,
    /// each bounded by its `dekto_core` constant.
    /// `"system"`, `"monospace"`, or a family this session declares, compared exactly.
    /// Any other string, a grammatical name included, is an unknown variant; a longer or
    /// non-string value fails as [`text()`] does.
    fn font_family(&self, value: Value<'_>) -> Result<FontFamily, DecodeError> {
        let spelling = text(value, MAX_FONT_FAMILY_BYTES)?;
        if let Some(generic) = GenericFontFamily::from_wire(&spelling) {
            return Ok(FontFamily::Generic(generic));
        }
        FamilyName::new(&spelling)
            .ok()
            .filter(|&name| self.families.contains(name))
            .map(FontFamily::Named)
            .ok_or_else(|| fail(Reason::UnknownVariant))
    }

    fn shadow(&self, value: Value<'_>) -> Result<Shadow, DecodeError> {
        scan_list! { shadow { color, offset_x, offset_y, blur } }

        let object = self.exact(value, &shadow::keys(self.keys))?;
        let offset = |value| ShadowOffset::new(number(value)?).map_err(|error| fail(error.into()));
        let blur = |value| ShadowBlur::new(number(value)?).map_err(|error| fail(error.into()));
        Ok(Shadow {
            color: object.required(shadow::field::color, |value| self.color(value))?,
            offset_x: object.required(shadow::field::offset_x, offset)?,
            offset_y: object.required(shadow::field::offset_y, offset)?,
            blur: object.required(shadow::field::blur, blur)?,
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

    fn length(&self, value: Value<'_>) -> Result<Length, DecodeError> {
        self.any_length(
            value,
            nonnegative,
            Length::Auto,
            Length::Points,
            Length::Percent,
        )
    }

    fn signed_length(&self, value: Value<'_>) -> Result<SignedLength, DecodeError> {
        self.any_length(
            value,
            finite,
            SignedLength::Auto,
            SignedLength::Points,
            SignedLength::Percent,
        )
    }

    /// `"auto"`, or an object with exactly one of `points` and `percent` holding a
    /// number that `number` accepts: `Length` takes nonnegative numbers and
    /// `SignedLength` finite ones.
    fn any_length<N, L>(
        &self,
        value: Value<'_>,
        number: impl FnOnce(Value<'_>) -> Result<N, DecodeError>,
        auto: L,
        points: impl FnOnce(N) -> L,
        percent: impl FnOnce(N) -> L,
    ) -> Result<L, DecodeError> {
        if value.is_string() {
            return if text(value, 32)? == "auto" {
                Ok(auto)
            } else {
                Err(fail(Reason::UnknownVariant))
            };
        }
        let object = self.scanned(value, &length::keys(self.keys))?;
        match object.present {
            length::points => object.required(length::field::points, number).map(points),
            length::percent => object.required(length::field::percent, number).map(percent),
            _ => Err(fail(Reason::VariantCount)),
        }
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
