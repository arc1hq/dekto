//! The `Style` object decoder: one fixed schema of wire keys, read in scan-list order.
use super::style_values::{
    align, align_content, align_self, border_style, cursor, direction, flex_wrap, font_family,
    font_numeric_spacing, font_style, font_weight, justify, overflow, position, text_align,
    text_decoration_line,
};
use super::{
    At, Atom, DecodeError, Decoder, Keys, Persistent, Presence, Reason, fail, finite, nonnegative,
    number, text,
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

        let (object, present) = self.scan(value, &style::keys(self.keys))?;
        let mut result = Style::default();
        if present.has(style::direction) {
            result.direction =
                Some(direction(self.get(&object, &self.keys.direction)?).field("direction")?);
        }
        if present.has(style::justify) {
            result.justify =
                Some(justify(self.get(&object, &self.keys.justify)?).field("justify")?);
        }
        if present.has(style::align) {
            result.align = Some(align(self.get(&object, &self.keys.align)?).field("align")?);
        }
        if present.has(style::gap) {
            result.gap = Some(nonnegative(self.get(&object, &self.keys.gap)?).field("gap")?);
        }
        if present.has(style::padding) {
            result.padding = Some(
                self.padding(self.get(&object, &self.keys.padding)?)
                    .field("padding")?,
            );
        }
        if present.has(style::margin) {
            result.margin = Some(
                self.margin(self.get(&object, &self.keys.margin)?)
                    .field("margin")?,
            );
        }
        if present.has(style::width) {
            result.width = Some(
                self.length(self.get(&object, &self.keys.width)?)
                    .field("width")?,
            );
        }
        if present.has(style::height) {
            result.height = Some(
                self.length(self.get(&object, &self.keys.height)?)
                    .field("height")?,
            );
        }
        if present.has(style::min_width) {
            result.min_width = Some(
                self.length(self.get(&object, &self.keys.min_width)?)
                    .field("min_width")?,
            );
        }
        if present.has(style::min_height) {
            result.min_height = Some(
                self.length(self.get(&object, &self.keys.min_height)?)
                    .field("min_height")?,
            );
        }
        if present.has(style::max_width) {
            result.max_width = Some(
                self.length(self.get(&object, &self.keys.max_width)?)
                    .field("max_width")?,
            );
        }
        if present.has(style::max_height) {
            result.max_height = Some(
                self.length(self.get(&object, &self.keys.max_height)?)
                    .field("max_height")?,
            );
        }
        if present.has(style::basis) {
            result.basis = Some(
                self.length(self.get(&object, &self.keys.basis)?)
                    .field("basis")?,
            );
        }
        if present.has(style::grow) {
            result.grow = Some(nonnegative(self.get(&object, &self.keys.grow)?).field("grow")?);
        }
        if present.has(style::shrink) {
            result.shrink =
                Some(nonnegative(self.get(&object, &self.keys.shrink)?).field("shrink")?);
        }
        if present.has(style::border_width) {
            result.border_width = Some(
                self.sides(self.get(&object, &self.keys.border_width)?)
                    .map(Edges::from)
                    .field("border_width")?,
            );
        }
        if present.has(style::border_radius) {
            result.border_radius = Some(
                self.sides(self.get(&object, &self.keys.border_radius)?)
                    .map(Corners::from)
                    .field("border_radius")?,
            );
        }
        if present.has(style::font_size) {
            result.font_size =
                Some(nonnegative(self.get(&object, &self.keys.font_size)?).field("font_size")?);
        }
        if present.has(style::line_height) {
            result.line_height =
                Some(nonnegative(self.get(&object, &self.keys.line_height)?).field("line_height")?);
        }
        if present.has(style::background) {
            result.background = Some(
                self.color(self.get(&object, &self.keys.background)?)
                    .field("background")?,
            );
        }
        if present.has(style::border_color) {
            result.border_color = Some(
                self.color(self.get(&object, &self.keys.border_color)?)
                    .field("border_color")?,
            );
        }
        if present.has(style::color) {
            result.color = Some(
                self.color(self.get(&object, &self.keys.color)?)
                    .field("color")?,
            );
        }
        if present.has(style::opacity) {
            result.opacity =
                Some(opacity(self.get(&object, &self.keys.opacity)?).field("opacity")?);
        }
        if present.has(style::font_weight) {
            result.font_weight =
                Some(font_weight(self.get(&object, &self.keys.font_weight)?).field("font_weight")?);
        }
        if present.has(style::font_family) {
            result.font_family =
                Some(font_family(self.get(&object, &self.keys.font_family)?).field("font_family")?);
        }
        if present.has(style::text_align) {
            result.text_align =
                Some(text_align(self.get(&object, &self.keys.text_align)?).field("text_align")?);
        }
        if present.has(style::overflow) {
            result.overflow =
                Some(overflow(self.get(&object, &self.keys.overflow)?).field("overflow")?);
        }
        if present.has(style::cursor) {
            result.cursor = Some(cursor(self.get(&object, &self.keys.cursor)?).field("cursor")?);
        }
        if present.has(style::transition_duration) {
            result.transition_duration = Some(
                transition_duration(self.get(&object, &self.keys.transition_duration)?)
                    .field("transition_duration")?,
            );
        }
        if present.has(style::transition_easing) {
            result.transition_easing = Some(
                transition_easing(self.get(&object, &self.keys.transition_easing)?)
                    .field("transition_easing")?,
            );
        }
        if present.has(style::position) {
            result.position =
                Some(position(self.get(&object, &self.keys.position)?).field("position")?);
        }
        if present.has(style::inset) {
            result.inset = Some(
                self.inset(self.get(&object, &self.keys.inset)?)
                    .field("inset")?,
            );
        }
        if present.has(style::flex_wrap) {
            result.flex_wrap =
                Some(flex_wrap(self.get(&object, &self.keys.flex_wrap)?).field("flex_wrap")?);
        }
        if present.has(style::align_self) {
            result.align_self =
                Some(align_self(self.get(&object, &self.keys.align_self)?).field("align_self")?);
        }
        if present.has(style::aspect_ratio) {
            result.aspect_ratio = Some(
                aspect_ratio(self.get(&object, &self.keys.aspect_ratio)?).field("aspect_ratio")?,
            );
        }
        if present.has(style::align_content) {
            result.align_content = Some(
                align_content(self.get(&object, &self.keys.align_content)?)
                    .field("align_content")?,
            );
        }
        if present.has(style::row_gap) {
            result.row_gap =
                Some(nonnegative(self.get(&object, &self.keys.row_gap)?).field("row_gap")?);
        }
        if present.has(style::column_gap) {
            result.column_gap =
                Some(nonnegative(self.get(&object, &self.keys.column_gap)?).field("column_gap")?);
        }
        if present.has(style::font_style) {
            result.font_style =
                Some(font_style(self.get(&object, &self.keys.font_style)?).field("font_style")?);
        }
        if present.has(style::text_decoration_line) {
            result.text_decoration_line = Some(
                text_decoration_line(self.get(&object, &self.keys.text_decoration_line)?)
                    .field("text_decoration_line")?,
            );
        }
        if present.has(style::text_decoration_color) {
            result.text_decoration_color = Some(
                self.color(self.get(&object, &self.keys.text_decoration_color)?)
                    .field("text_decoration_color")?,
            );
        }
        if present.has(style::font_numeric_spacing) {
            result.font_numeric_spacing = Some(
                font_numeric_spacing(self.get(&object, &self.keys.font_numeric_spacing)?)
                    .field("font_numeric_spacing")?,
            );
        }
        if present.has(style::border_style) {
            result.border_style = Some(
                border_style(self.get(&object, &self.keys.border_style)?).field("border_style")?,
            );
        }
        if present.has(style::shadow) {
            result.shadow = Some(
                self.shadow(self.get(&object, &self.keys.shadow)?)
                    .field("shadow")?,
            );
        }
        Ok(result)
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
