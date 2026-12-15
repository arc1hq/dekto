use crate::{
    AspectRatio, FamilyName, Finite, ListAxis, NonNegative, Opacity, ShadowBlur, ShadowOffset,
    TransitionDuration, WireEnum,
};

mod color_value;
#[cfg(feature = "serde")]
mod wire;

pub use color_value::{ColorValue, SystemColor};

wire_enum! {
    /// Native transition curves; these are not CSS cubic-bezier curves.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
    pub enum TransitionEasing {
        /// Constant speed.
        Linear = "linear",
        /// Quadratic acceleration.
        EaseIn = "ease_in",
        /// Quintic deceleration.
        EaseOut = "ease_out",
        /// Quadratic acceleration and deceleration; the protocol default.
        #[default]
        EaseInOut = "ease_in_out",
    }
}

wire_enum! {
    /// Flex main-axis orientation.
    #[derive(Debug, Clone, PartialEq, Copy)]
    pub enum Direction {
        /// Lay children along the horizontal main axis.
        Row = "row",
        /// Lay children along the vertical main axis.
        Column = "column",
    }
}

wire_enum! {
    /// Flex main-axis free-space distribution.
    #[derive(Debug, Clone, PartialEq, Copy)]
    pub enum Justify {
        /// Align to the leading edge of the relevant axis.
        Start = "start",
        /// Center on the relevant axis.
        Center = "center",
        /// Align to the trailing edge of the relevant axis.
        End = "end",
        /// Distribute free space between items.
        SpaceBetween = "space_between",
        /// Distribute space around items with half space at edges.
        SpaceAround = "space_around",
        /// Distribute equal space between items and at edges.
        SpaceEvenly = "space_evenly",
    }
}

wire_enum! {
    /// Flex cross-axis alignment.
    #[derive(Debug, Clone, PartialEq, Copy)]
    pub enum Align {
        /// Align to the leading edge of the relevant axis.
        Start = "start",
        /// Center on the relevant axis.
        Center = "center",
        /// Align to the trailing edge of the relevant axis.
        End = "end",
        /// Stretch auto-sized items across the cross axis.
        Stretch = "stretch",
    }
}

wire_enum! {
    /// Whether a container lays its children on one line or breaks them onto more.
    #[derive(Debug, Clone, PartialEq, Eq, Copy)]
    pub enum FlexWrap {
        /// Every child on one line, which may overflow the container.
        NoWrap = "no_wrap",
        /// A child that would overflow the main axis starts a new line after the last one.
        Wrap = "wrap",
    }
}

wire_enum! {
    /// How a wrapping container distributes its lines along its cross axis. Only a
    /// container that wraps and whose cross size leaves room beyond its lines (a declared,
    /// minimum or stretched size) has free cross space to distribute, so every other
    /// container lays out the same whatever it declares.
    #[derive(Debug, Clone, PartialEq, Eq, Copy)]
    pub enum AlignContent {
        /// Pack the lines at the cross start.
        Start = "start",
        /// Center the lines on the cross axis.
        Center = "center",
        /// Pack the lines at the cross end.
        End = "end",
        /// Share the free cross space between the lines, which grow by equal amounts.
        Stretch = "stretch",
        /// Distribute the free space between the lines, none before the first or after the last.
        SpaceBetween = "space_between",
        /// Distribute the free space around the lines, half a share before the first and after the last.
        SpaceAround = "space_around",
        /// Distribute the free space in equal shares between the lines and at both ends.
        SpaceEvenly = "space_evenly",
    }
}

wire_enum! {
    /// One flex item's cross-axis alignment, overriding its parent's `align`.
    #[derive(Debug, Clone, PartialEq, Eq, Copy)]
    pub enum AlignSelf {
        /// The parent's `align`, as if the field were unset.
        Auto = "auto",
        /// Align to the leading edge of the cross axis.
        Start = "start",
        /// Center on the cross axis.
        Center = "center",
        /// Align to the trailing edge of the cross axis.
        End = "end",
        /// Stretch across the line when the item's cross size is auto.
        Stretch = "stretch",
    }
}

wire_enum! {
    /// Paragraph inline text alignment.
    #[derive(Debug, Clone, PartialEq, Copy)]
    pub enum TextAlign {
        /// Align to the leading edge of the relevant axis.
        Start = "start",
        /// Center on the relevant axis.
        Center = "center",
        /// Align to the trailing edge of the relevant axis.
        End = "end",
    }
}

wire_enum! {
    /// Whether a `View` clips the painting and hit testing of its descendants.
    #[derive(Debug, Clone, PartialEq, Eq, Copy)]
    pub enum Overflow {
        /// Descendants paint and receive input outside the view's box.
        Visible = "visible",
        /// Descendants are clipped to the view's padding box.
        Hidden = "hidden",
    }
}

wire_enum! {
    /// Pointer cursor shown while the pointer is over a node or its descendants.
    #[derive(Debug, Clone, PartialEq, Eq, Copy)]
    pub enum Cursor {
        /// The platform's ordinary arrow.
        Default = "default",
        /// A pointing hand, conventional for links and buttons.
        Pointer = "pointer",
        /// A text-selection I-beam.
        Text = "text",
    }
}

wire_enum! {
    /// Portable text weight choices.
    #[derive(Debug, Clone, PartialEq, Copy)]
    pub enum FontWeight {
        /// Normal text weight (400).
        Normal = "normal",
        /// Medium text weight (500).
        Medium = "medium",
        /// Semibold text weight (600).
        Semibold = "semibold",
        /// Bold text weight (700).
        Bold = "bold",
    }
}

wire_enum! {
    /// The two generic text families, the spellings `font_family` takes besides a
    /// declared family's name.
    #[derive(Debug, Clone, PartialEq, Eq, Copy)]
    pub enum GenericFontFamily {
        /// The platform's proportional UI font.
        System = "system",
        /// The platform's monospaced UI font, every glyph one advance wide.
        Monospace = "monospace",
    }
}

/// A text family: one of the two generic families, or a family the app declares in
/// `assets/fonts/<Family>/`. A declared name can never spell a generic one, so every
/// `font_family` string means exactly one value. Whether a session declares the name is
/// the decoder's check, against that session's `Startup::fonts`; this type checks only
/// the name's grammar. `Copy` and inline, so styles and overlays copy it without
/// allocating.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FontFamily {
    /// `"system"` or `"monospace"`.
    Generic(GenericFontFamily),
    /// A declared family, by its folder name.
    Named(FamilyName),
}

impl FontFamily {
    /// The platform's proportional UI font, the family text without one inherits.
    pub const SYSTEM: Self = Self::Generic(GenericFontFamily::System);
    /// The platform's monospaced UI font.
    pub const MONOSPACE: Self = Self::Generic(GenericFontFamily::Monospace);

    /// The wire string: a generic spelling or the declared family's name.
    #[must_use]
    pub fn as_str(&self) -> &str {
        match self {
            Self::Generic(generic) => generic.as_wire(),
            Self::Named(name) => name.as_str(),
        }
    }
}

wire_enum! {
    /// Whether text takes the upright or the italic face of its family. There is no
    /// oblique: React Native has none.
    #[derive(Debug, Clone, PartialEq, Eq, Copy)]
    pub enum FontStyle {
        /// The upright face.
        Normal = "normal",
        /// The family's italic face at the same weight.
        Italic = "italic",
    }
}

wire_enum! {
    /// How wide the family's digits are. React Native names these `fontVariant` members
    /// `proportional-nums` and `tabular-nums`; no other member reaches the wire.
    #[derive(Debug, Clone, PartialEq, Eq, Copy)]
    pub enum FontNumericSpacing {
        /// The family's own digit advances, the default.
        Proportional = "proportional",
        /// Every digit one advance wide (OpenType `tnum`), so columns of figures align.
        Tabular = "tabular",
    }
}

wire_enum! {
    /// The lines drawn across text. `None` is a value, not an absence: a nested span that
    /// declares it draws no line where its parent span draws one.
    #[derive(Debug, Clone, PartialEq, Eq, Copy)]
    pub enum TextDecorationLine {
        /// No line, even where an enclosing span draws one.
        None = "none",
        /// A line under the text.
        Underline = "underline",
        /// A line through the text.
        LineThrough = "line_through",
        /// Both lines.
        UnderlineLineThrough = "underline_line_through",
    }
}

/// Dimensions use points, finite nonnegative percentages, or intrinsic sizing.
#[derive(Debug, Clone, PartialEq, Copy)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum Length {
    /// Logical pixels, independent of device scale.
    Points(NonNegative),
    /// Percentage of the containing block.
    Percent(NonNegative),
    /// Let layout determine the dimension.
    Auto,
}

/// Box offsets: points, percentages or auto, each signed and finite with magnitude
/// at most 2^24. Unlike `Length`, negative values are legal, as box offsets need.
#[derive(Debug, Clone, PartialEq, Copy)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum SignedLength {
    /// Logical pixels, independent of device scale.
    Points(Finite),
    /// Percentage of the containing block's matching axis.
    Percent(Finite),
    /// No offset from this edge.
    Auto,
}

/// One margin edge: finite signed points (magnitude at most 2^24), or `Auto`. An auto
/// edge takes an equal share of the positive free space left on its axis after flexible
/// lengths resolve, so it never grows a box; it is zero where no free space is left and
/// wherever native places the box itself.
#[derive(Debug, Clone, PartialEq, Copy)]
pub enum MarginEdge {
    /// Logical pixels, independent of device scale; negative values are legal.
    Points(Finite),
    /// A share of the free space on this edge's axis.
    Auto,
}

impl From<Finite> for MarginEdge {
    fn from(points: Finite) -> Self {
        Self::Points(points)
    }
}

wire_enum! {
    /// How a box takes part in its parent's layout.
    #[derive(Debug, Clone, PartialEq, Eq, Copy)]
    pub enum Position {
        /// In flow; `inset` offsets the laid-out box without moving siblings.
        Relative = "relative",
        /// Out of flow, placed by `inset` against the parent's padding box.
        Absolute = "absolute",
    }
}

/// RGBA channels in 0..=255; alpha is also an integer channel.
#[derive(Debug, Clone, PartialEq, Copy)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(from = "[u8; 4]", into = "[u8; 4]"))]
pub struct Color {
    /// Red channel.
    pub r: u8,
    /// Green channel.
    pub g: u8,
    /// Blue channel.
    pub b: u8,
    /// Alpha channel.
    pub a: u8,
}

impl From<[u8; 4]> for Color {
    fn from([r, g, b, a]: [u8; 4]) -> Self {
        Self { r, g, b, a }
    }
}

impl From<Color> for [u8; 4] {
    fn from(color: Color) -> Self {
        [color.r, color.g, color.b, color.a]
    }
}

/// Clockwise per-edge values: top, right, bottom, left.
#[derive(Debug, Clone, PartialEq, Copy)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(
    feature = "serde",
    serde(
        from = "[T; 4]",
        into = "[T; 4]",
        bound(
            serialize = "T: Clone + serde::Serialize",
            deserialize = "T: serde::Deserialize<'de>"
        )
    )
)]
pub struct Edges<T> {
    /// Top inset.
    pub top: T,
    /// Right inset.
    pub right: T,
    /// Bottom inset.
    pub bottom: T,
    /// Left inset.
    pub left: T,
}

impl<T: Copy> Edges<T> {
    /// The same value on every edge.
    pub const fn all(value: T) -> Self {
        Self {
            top: value,
            right: value,
            bottom: value,
            left: value,
        }
    }
}

impl<T> From<[T; 4]> for Edges<T> {
    fn from([top, right, bottom, left]: [T; 4]) -> Self {
        Self {
            top,
            right,
            bottom,
            left,
        }
    }
}

impl<T> From<Edges<T>> for [T; 4] {
    fn from(edges: Edges<T>) -> Self {
        [edges.top, edges.right, edges.bottom, edges.left]
    }
}

/// Clockwise per-corner values from the top left: top left, top right, bottom right,
/// bottom left.
#[derive(Debug, Clone, PartialEq, Copy)]
pub struct Corners<T> {
    /// Top-left corner.
    pub top_left: T,
    /// Top-right corner.
    pub top_right: T,
    /// Bottom-right corner.
    pub bottom_right: T,
    /// Bottom-left corner.
    pub bottom_left: T,
}

impl<T: Copy> Corners<T> {
    /// The same value at every corner.
    pub const fn all(value: T) -> Self {
        Self {
            top_left: value,
            top_right: value,
            bottom_right: value,
            bottom_left: value,
        }
    }
}

impl<T> From<[T; 4]> for Corners<T> {
    fn from([top_left, top_right, bottom_right, bottom_left]: [T; 4]) -> Self {
        Self {
            top_left,
            top_right,
            bottom_right,
            bottom_left,
        }
    }
}

impl<T> From<Corners<T>> for [T; 4] {
    fn from(corners: Corners<T>) -> Self {
        [
            corners.top_left,
            corners.top_right,
            corners.bottom_right,
            corners.bottom_left,
        ]
    }
}

wire_enum! {
    /// How a border's sides are stroked.
    #[derive(Debug, Clone, PartialEq, Eq, Copy)]
    pub enum BorderStyle {
        /// A continuous stroke, the default.
        Solid = "solid",
        /// A stroke broken into dashes.
        Dashed = "dashed",
    }
}

/// One drop shadow under a box, following its border box and corner radii. JS folds
/// React Native's `shadowOpacity` into the colour's alpha; a zero alpha draws nothing,
/// which an overlay sends to remove its base's shadow.
#[derive(Debug, Clone, PartialEq, Copy)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(deny_unknown_fields))]
pub struct Shadow {
    /// Straight RGBA paint, opacity already applied to alpha.
    pub color: Color,
    /// Horizontal offset in logical points; positive moves the shadow right.
    pub offset_x: ShadowOffset,
    /// Vertical offset in logical points; positive moves the shadow down.
    pub offset_y: ShadowOffset,
    /// Blur radius in logical points; zero is a sharp edge.
    pub blur: ShadowBlur,
}

// A field whose wire form is not its type's own (a number or a four-value tuple) names
// its serde reader and writer after its decoder; every other field reads through
// `wire::non_null` and writes through its type.
#[cfg(feature = "serde")]
macro_rules! style_read {
    () => {
        wire::non_null
    };
    ($read:path) => {
        $read
    };
}

macro_rules! style {
    ($(#[doc = $doc:literal] pub $name:ident: Option<$ty:ty> => $decode:ident => $path:literal $(| $read:path, $write:literal)?,)*) => {
        /// Complete validated style overrides. Absence selects protocol defaults.
        #[derive(Debug, Clone, PartialEq, Default)]
        #[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
        #[cfg_attr(feature = "serde", serde(deny_unknown_fields))]
        pub struct Style {
            $(
                #[doc = $doc]
                #[cfg_attr(feature = "serde", serde(default, skip_serializing_if = "Option::is_none", deserialize_with = $path $(, serialize_with = $write)?))]
                pub $name: Option<$ty>,
            )*
        }

        impl Style {
            /// Copies every field `top` sets over this style, leaving the others as
            /// they are: the protocol's overlay merge, applied once per active overlay.
            pub fn overlay(&mut self, top: &Self) {
                $(
                    if top.$name.is_some() {
                        self.$name = top.$name;
                    }
                )*
            }

            /// Whether no field is set.
            #[must_use]
            pub fn is_empty(&self) -> bool {
                true $(&& self.$name.is_none())*
            }
        }

        $(
            #[cfg(feature = "serde")]
            fn $decode<'de, D>(deserializer: D) -> Result<Option<$ty>, D::Error>
            where
                D: serde::Deserializer<'de>,
            {
                style_read!($($read)?)(deserializer).map_err(|source| {
                    serde::de::Error::custom(wire::FieldDiagnostic {
                        field: stringify!($name),
                        source,
                    })
                })
            }
        )*
    }
}

style! {
    /// Whole milliseconds in 0..=`MAX_TRANSITION_DURATION_MS`; defaults to zero (no transition).
    pub transition_duration: Option<TransitionDuration> => decode_style_transition_duration => "decode_style_transition_duration",
    /// Native easing curve; defaults to `ease_in_out`.
    pub transition_easing: Option<TransitionEasing> => decode_style_transition_easing => "decode_style_transition_easing",
    /// Flex main axis; defaults to column.
    pub direction: Option<Direction> => decode_style_direction => "decode_style_direction",
    /// Main-axis free-space distribution; defaults to start.
    pub justify: Option<Justify> => decode_style_justify => "decode_style_justify",
    /// Cross-axis alignment; defaults to stretch.
    pub align: Option<Align> => decode_style_align => "decode_style_align",
    /// Whether children wrap onto more lines; defaults to one line.
    pub flex_wrap: Option<FlexWrap> => decode_style_flex_wrap => "decode_style_flex_wrap",
    /// Line distribution of a wrapping container; defaults to start.
    pub align_content: Option<AlignContent> => decode_style_align_content => "decode_style_align_content",
    /// This item's cross-axis alignment; defaults to auto, the parent's `align`.
    pub align_self: Option<AlignSelf> => decode_style_align_self => "decode_style_align_self",
    /// Width divided by height of an axis left auto; defaults to none.
    pub aspect_ratio: Option<AspectRatio> => decode_style_aspect_ratio => "decode_style_aspect_ratio",
    /// Nonnegative logical-point spacing between children on both axes; defaults to zero.
    pub gap: Option<NonNegative> => decode_style_gap => "decode_style_gap",
    /// Nonnegative logical-point spacing between rows (the vertical gap); defaults to `gap`.
    pub row_gap: Option<NonNegative> => decode_style_row_gap => "decode_style_row_gap",
    /// Nonnegative logical-point spacing between columns (the horizontal gap); defaults to `gap`.
    pub column_gap: Option<NonNegative> => decode_style_column_gap => "decode_style_column_gap",
    /// Clockwise nonnegative logical-point insets; defaults to zero.
    pub padding: Option<Edges<NonNegative>> => decode_style_padding => "decode_style_padding",
    /// Clockwise margins, each finite signed logical points or auto; defaults to zero.
    pub margin: Option<Edges<MarginEdge>> => decode_style_margin => "decode_style_margin",
    /// Flow participation; defaults to relative.
    pub position: Option<Position> => decode_style_position => "decode_style_position",
    /// Clockwise signed box offsets; defaults to auto on every edge.
    pub inset: Option<Edges<SignedLength>> => decode_style_inset => "decode_style_inset",
    /// Width in logical points; defaults to auto.
    pub width: Option<Length> => decode_style_width => "decode_style_width",
    /// Height in logical points; defaults to auto.
    pub height: Option<Length> => decode_style_height => "decode_style_height",
    /// Min width in logical points; defaults to auto.
    pub min_width: Option<Length> => decode_style_min_width => "decode_style_min_width",
    /// Min height in logical points; defaults to auto.
    pub min_height: Option<Length> => decode_style_min_height => "decode_style_min_height",
    /// Max width in logical points; defaults to auto.
    pub max_width: Option<Length> => decode_style_max_width => "decode_style_max_width",
    /// Max height in logical points; defaults to auto.
    pub max_height: Option<Length> => decode_style_max_height => "decode_style_max_height",
    /// Nonnegative flex growth factor; defaults to zero.
    pub grow: Option<NonNegative> => decode_style_grow => "decode_style_grow",
    /// Nonnegative flex shrink factor; defaults to one.
    pub shrink: Option<NonNegative> => decode_style_shrink => "decode_style_shrink",
    /// Initial main-axis size before flex distribution; defaults to auto.
    pub basis: Option<Length> => decode_style_basis => "decode_style_basis",
    /// Straight RGBA fill; defaults to transparent.
    pub background: Option<ColorValue> => decode_style_background => "decode_style_background",
    /// Clockwise nonnegative border widths in logical points; defaults to zero.
    pub border_width: Option<Edges<NonNegative>> => decode_style_border_width => "decode_style_border_width" | wire::uniform, "wire::write_uniform",
    /// Straight RGBA border paint; defaults to transparent.
    pub border_color: Option<ColorValue> => decode_style_border_color => "decode_style_border_color",
    /// Nonnegative corner radii in logical points from the top left, clockwise; defaults to zero.
    pub border_radius: Option<Corners<NonNegative>> => decode_style_border_radius => "decode_style_border_radius" | wire::uniform, "wire::write_uniform",
    /// Solid or dashed border strokes; defaults to solid.
    pub border_style: Option<BorderStyle> => decode_style_border_style => "decode_style_border_style",
    /// Ancestor-multiplied alpha factor in 0..=1; defaults to one.
    pub opacity: Option<Opacity> => decode_style_opacity => "decode_style_opacity",
    /// Straight RGBA text paint; inherits through Text, otherwise opaque black.
    pub color: Option<ColorValue> => decode_style_color => "decode_style_color",
    /// Text size in logical points; inherits, otherwise 14.
    pub font_size: Option<NonNegative> => decode_style_font_size => "decode_style_font_size",
    /// Text weight 400, 500, 600 or 700; inherits, otherwise normal.
    pub font_weight: Option<FontWeight> => decode_style_font_weight => "decode_style_font_weight",
    /// Generic or declared text family; inherits, otherwise system.
    pub font_family: Option<FontFamily> => decode_style_font_family => "decode_style_font_family",
    /// Upright or italic face; inherits, otherwise normal.
    pub font_style: Option<FontStyle> => decode_style_font_style => "decode_style_font_style",
    /// Proportional or tabular digits; inherits, otherwise proportional.
    pub font_numeric_spacing: Option<FontNumericSpacing> => decode_style_font_numeric_spacing => "decode_style_font_numeric_spacing",
    /// Text line height in logical points; inherits, otherwise 1.2 times font size.
    pub line_height: Option<NonNegative> => decode_style_line_height => "decode_style_line_height",
    /// Paragraph inline alignment; inherits, otherwise start.
    pub text_align: Option<TextAlign> => decode_style_text_align => "decode_style_text_align",
    /// Lines under or through text; inherits, otherwise none.
    pub text_decoration_line: Option<TextDecorationLine> => decode_style_text_decoration_line => "decode_style_text_decoration_line",
    /// Straight RGBA paint of those lines; inherits, otherwise the text's colour.
    pub text_decoration_color: Option<ColorValue> => decode_style_text_decoration_color => "decode_style_text_decoration_color",
    /// View clipping of descendants to the padding box; defaults to visible. No effect on Text.
    pub overflow: Option<Overflow> => decode_style_overflow => "decode_style_overflow",
    /// Pointer cursor over this node and its descendants, innermost first; defaults to the arrow.
    pub cursor: Option<Cursor> => decode_style_cursor => "decode_style_cursor",
    /// One drop shadow under the box; defaults to none.
    pub shadow: Option<Shadow> => decode_style_shadow => "decode_style_shadow",
}

impl Style {
    /// The space between rows, which is the vertical gap: `row_gap` when set, else
    /// `gap`. The specific field wins over the general one after any overlay merge.
    #[must_use]
    pub fn resolved_row_gap(&self) -> Option<NonNegative> {
        self.row_gap.or(self.gap)
    }

    /// The space between columns, which is the horizontal gap: `column_gap` when set,
    /// else `gap`.
    #[must_use]
    pub fn resolved_column_gap(&self) -> Option<NonNegative> {
        self.column_gap.or(self.gap)
    }

    /// The space between consecutive rows of a list laid out along `axis`: a vertical
    /// list stacks its rows, so the row gap spaces them; a horizontal list lays them
    /// side by side, so the column gap does.
    #[must_use]
    pub fn list_gap(&self, axis: ListAxis) -> Option<NonNegative> {
        match axis {
            ListAxis::Vertical => self.resolved_row_gap(),
            ListAxis::Horizontal => self.resolved_column_gap(),
        }
    }

    /// Whether `self` and `other` set the same value, or both leave unset, every field
    /// that can change a box's size or position or a paragraph's shaping and line
    /// breaks. When this holds, the two styles differ at most in paint: fills, colours,
    /// corner radii, opacity, shadows, alignment of already broken lines and the cursor.
    ///
    /// Fields are compared as declared, so an unset field differs from one set to its
    /// default. Adding a `Style` field does not compile until it is classified here.
    #[must_use]
    pub fn same_layout(&self, other: &Self) -> bool {
        let Self {
            // Timing declarations do not change target layout.
            transition_duration: _,
            transition_easing: _,
            // Flex main axis: places and sizes children.
            direction,
            // Distributes main-axis free space: moves children.
            justify,
            // Cross-axis alignment; `stretch` sizes children.
            align,
            // Breaks children onto lines: moves and sizes them.
            flex_wrap,
            // Distributes a wrapping container's lines; `stretch` sizes them.
            align_content,
            // This item's cross-axis alignment; `stretch` sizes it.
            align_self,
            // Sizes an auto axis from the other.
            aspect_ratio,
            // Space between children.
            gap,
            row_gap,
            column_gap,
            // Insets the content box.
            padding,
            // Offsets and sizes the margin box.
            margin,
            // Takes the box out of flow, or keeps it in.
            position,
            // Offsets the box; on an absolute box with opposing edges set, sizes it.
            inset,
            // Box size.
            width,
            height,
            min_width,
            min_height,
            max_width,
            max_height,
            // Flex distribution sizes items.
            grow,
            shrink,
            basis,
            // Paint only: fill.
            background: _,
            // Insets the content box like padding.
            border_width,
            // Paint only: stroke colour.
            border_color: _,
            // Paint only: GPUI corner radii change neither boxes nor clips.
            border_radius: _,
            // Paint only: how the stroke is drawn.
            border_style: _,
            // Paint only: alpha.
            opacity: _,
            // Paint only: text colour, which never changes glyph advances.
            color: _,
            // Text metrics: shaping and line breaks.
            font_size,
            font_weight,
            font_family,
            // Selects another face: reshapes.
            font_style,
            // Changes digit advances: reshapes.
            font_numeric_spacing,
            line_height,
            // Paint only: positions glyphs within lines already broken.
            text_align: _,
            // Paint only: strokes over glyphs already placed.
            text_decoration_line: _,
            text_decoration_color: _,
            // Hidden overflow drops the automatic minimum size to zero.
            overflow,
            // Paint only: the pointer image.
            cursor: _,
            // Paint only: ink outside the box, which moves and sizes nothing and is no
            // scrollable overflow.
            shadow: _,
        } = self;
        *direction == other.direction
            && *justify == other.justify
            && *align == other.align
            && *flex_wrap == other.flex_wrap
            && *align_content == other.align_content
            && *align_self == other.align_self
            && *aspect_ratio == other.aspect_ratio
            && *gap == other.gap
            && *row_gap == other.row_gap
            && *column_gap == other.column_gap
            && *padding == other.padding
            && *margin == other.margin
            && *position == other.position
            && *inset == other.inset
            && *width == other.width
            && *height == other.height
            && *min_width == other.min_width
            && *min_height == other.min_height
            && *max_width == other.max_width
            && *max_height == other.max_height
            && *grow == other.grow
            && *shrink == other.shrink
            && *basis == other.basis
            && *border_width == other.border_width
            && *font_size == other.font_size
            && *font_weight == other.font_weight
            && *font_family == other.font_family
            && *font_style == other.font_style
            && *font_numeric_spacing == other.font_numeric_spacing
            && *line_height == other.line_height
            && *overflow == other.overflow
    }
}

/// A partial `Style` applied over `Props::style` while a node is hovered or pressed.
/// Fields it sets override the base style's; fields it leaves unset keep them.
///
/// Stored boxed and only when non-empty, so a node without overlays pays one pointer
/// per overlay instead of a whole inline `Style`. An empty overlay has exactly one
/// representation, so equality compares contents.
#[derive(Debug, Clone, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(
    feature = "serde",
    serde(from = "crate::protocol::wire::MapOnly<Style>", into = "Style")
)]
pub struct Overlay(Option<Box<Style>>);

impl Overlay {
    /// The overlay setting exactly the fields `style` sets.
    #[must_use]
    pub fn new(style: Style) -> Self {
        if style.is_empty() {
            Self(None)
        } else {
            Self(Some(Box::new(style)))
        }
    }

    /// The fields this overlay sets, or `None` when it sets none.
    #[must_use]
    pub fn style(&self) -> Option<&Style> {
        self.0.as_deref()
    }

    /// Whether the overlay sets no field.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_none()
    }

    /// Whether the two overlays set the same layout fields to the same values, as
    /// `Style::same_layout` defines them. An empty overlay sets no field.
    #[must_use]
    pub fn same_layout(&self, other: &Self) -> bool {
        match (self.style(), other.style()) {
            (None, None) => true,
            (Some(left), Some(right)) => left.same_layout(right),
            (Some(set), None) | (None, Some(set)) => set.same_layout(&Style::default()),
        }
    }
}

impl From<Style> for Overlay {
    fn from(style: Style) -> Self {
        Self::new(style)
    }
}

impl From<Overlay> for Style {
    fn from(overlay: Overlay) -> Self {
        overlay.0.map(|style| *style).unwrap_or_default()
    }
}

/// Out-of-line style with shared defaults and copy-on-write mutation.
/// Cloning preserves value semantics: later writes cannot change another owner.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(
    feature = "serde",
    serde(from = "crate::protocol::wire::MapOnly<Style>", into = "Style")
)]
pub struct StyleStorage(std::sync::Arc<Style>);

impl Default for StyleStorage {
    fn default() -> Self {
        static DEFAULT: std::sync::LazyLock<std::sync::Arc<Style>> =
            std::sync::LazyLock::new(|| std::sync::Arc::new(Style::default()));
        Self(std::sync::Arc::clone(&DEFAULT))
    }
}

impl From<Style> for StyleStorage {
    fn from(style: Style) -> Self {
        if style == Style::default() {
            Self::default()
        } else {
            Self(std::sync::Arc::new(style))
        }
    }
}

impl From<StyleStorage> for Style {
    fn from(style: StyleStorage) -> Self {
        std::sync::Arc::unwrap_or_clone(style.0)
    }
}

impl std::ops::Deref for StyleStorage {
    type Target = Style;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl std::ops::DerefMut for StyleStorage {
    fn deref_mut(&mut self) -> &mut Self::Target {
        std::sync::Arc::make_mut(&mut self.0)
    }
}

#[cfg(test)]
mod storage_tests {
    use super::{Style, StyleStorage};

    #[cfg(feature = "serde")]
    #[test]
    fn overlay_values_and_set_patches_require_maps() -> Result<(), Box<dyn std::error::Error>> {
        let fixture = crate::fixture::parse(include_str!(
            "../../../fixtures/protocol/overlay-map-only.json"
        ))?;
        for step in fixture
            .get("steps")
            .and_then(serde_json::Value::as_array)
            .ok_or("missing fixture steps")?
        {
            let batch = step.get("batch").ok_or("missing fixture batch")?;
            // Otherwise a batch could be refused for its version, not for its overlay.
            assert_eq!(batch["version"], crate::PROTOCOL_VERSION);
            assert!(
                serde_json::from_value::<crate::Batch>(batch.clone()).is_err(),
                "accepted malformed overlay: {batch}"
            );
        }
        let overlay: super::Overlay = serde_json::from_str("{}")?;
        assert!(overlay.is_empty());
        assert_eq!(serde_json::to_value(overlay)?, serde_json::json!({}));
        for (wire, expected) in [
            (serde_json::json!({}), crate::Patch::Keep),
            (
                serde_json::json!({"hover_style":"keep"}),
                crate::Patch::Keep,
            ),
            (
                serde_json::json!({"hover_style":"reset"}),
                crate::Patch::Reset,
            ),
            (
                serde_json::json!({"hover_style":{"set":{}}}),
                crate::Patch::Set(super::Overlay::default()),
            ),
        ] {
            let patch: crate::PropsPatch = serde_json::from_value(wire)?;
            assert_eq!(patch.hover_style, expected);
        }
        Ok(())
    }

    #[test]
    fn defaults_share_storage_and_writes_preserve_value_semantics() {
        let initial = StyleStorage::default();
        let explicit: StyleStorage = Style::default().into();
        assert!(std::sync::Arc::ptr_eq(&initial.0, &explicit.0));
        let mut changed = initial.clone();
        changed.direction = Some(super::Direction::Row);
        assert_eq!(*initial, Style::default());
        assert_ne!(*initial, *changed);
        let mut cloned = changed.clone();
        cloned.direction = None;
        assert_ne!(*cloned, *changed);
    }
}
