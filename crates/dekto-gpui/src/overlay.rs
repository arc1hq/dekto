//! Inactive-window, focus, hover, pressed, selected and drop-target overlays: which one
//! applies to a node, the style a node is drawn with, and what a change of overlay can
//! affect.
//!
//! The protocol's merge is `style`, then `focus_style` while the node is the focus target
//! of a key window and is focus-visible, a text field or a calendar's day (the renderer's
//! `shows_ring_on`),
//! `hover_style` while hovered, `pressed_style` while pressed, `inactive_style` while the
//! window is not key (v53), `selected_style` while the nearest list row is selected in an
//! emphasized list and `drop_style` while the node is the resolved target of a file drag,
//! each set field overriding the one before.
//!
//! The inactive look covers the hover and held ones because a control declares it on
//! several nodes at once: a filled button greys its face and darkens its title. A held
//! face over the grey one left that dark title on the accent colour while a Command-click
//! held the button in a window that stayed behind (hue-10). A plain click makes the window
//! key, and its held look shows from that frame.
use dekto_core::{Cursor, Props, Style};
use std::borrow::Cow;

/// Which interaction states a node is currently in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent states that hold at the same time, not states of one machine"
)]
pub(crate) struct Activity {
    /// The node's window is not key (v53): `inactive_style` applies.
    pub(crate) inactive: bool,
    /// The node is the focus target of a key window and shows its ring, as it is
    /// focus-visible or a text field: `focus_style` applies.
    pub(crate) focused: bool,
    /// The pointer's hover target is the node or one of its descendants:
    /// `hover_style` applies.
    pub(crate) hovered: bool,
    /// A held primary-button press or Space key will deliver to the node or to one of
    /// its descendants, or the node is a Text directly in the View it will deliver to and
    /// takes no press itself: `pressed_style` applies.
    pub(crate) pressed: bool,
    /// The node is the resolved target of a file drag over the window.
    pub(crate) drop_target: bool,
    /// Nearest list row is selected in an emphasized list.
    pub(crate) selected: bool,
}

impl Activity {
    /// Neither hovered nor pressed: the base style alone.
    pub(crate) const IDLE: Self = Self {
        inactive: false,
        focused: false,
        hovered: false,
        pressed: false,
        drop_target: false,
        selected: false,
    };
}

/// Which of a node's overlays a state change concerns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum State {
    Inactive,
    Focused,
    Hovered,
    Pressed,
    DropTarget,
    Selected,
}

impl State {
    /// The overlay this state applies.
    pub(crate) fn overlay(self, props: &Props) -> Option<&Style> {
        match self {
            Self::Inactive => props.inactive_style.style(),
            Self::Focused => props.focus_style.style(),
            Self::Hovered => props.hover_style.style(),
            Self::Pressed => props.pressed_style.style(),
            Self::DropTarget => props.drop_style.style(),
            Self::Selected => props.selected_style.style(),
        }
    }
}

/// Whether `props` declares any overlay, so its activity can matter at all.
pub(crate) fn has_overlays(props: &Props) -> bool {
    !props.inactive_style.is_empty()
        || !props.focus_style.is_empty()
        || !props.hover_style.is_empty()
        || !props.pressed_style.is_empty()
        || !props.drop_style.is_empty()
        || !props.selected_style.is_empty()
}

/// The style a node with `props` is drawn with in `activity`. Borrowed, with no
/// allocation, unless an active overlay sets a field.
pub(crate) fn effective(props: &Props, activity: Activity) -> Cow<'_, Style> {
    let inactive = props.inactive_style.style().filter(|_| activity.inactive);
    let focus = props.focus_style.style().filter(|_| activity.focused);
    let hover = props.hover_style.style().filter(|_| activity.hovered);
    let pressed = props.pressed_style.style().filter(|_| activity.pressed);
    let drop = props.drop_style.style().filter(|_| activity.drop_target);
    let selected = props.selected_style.style().filter(|_| activity.selected);
    if selected.is_none()
        && inactive.is_none()
        && focus.is_none()
        && hover.is_none()
        && pressed.is_none()
        && drop.is_none()
    {
        return Cow::Borrowed(&props.style);
    }
    let mut style = (*props.style).clone();
    for overlay in [focus, hover, pressed, inactive, selected, drop]
        .into_iter()
        .flatten()
    {
        style.overlay(overlay);
    }
    Cow::Owned(style)
}

/// One field of the effective style, read without building it.
pub(crate) fn field<T: Copy>(
    props: &Props,
    activity: Activity,
    read: impl Fn(&Style) -> Option<T>,
) -> Option<T> {
    let drop = props
        .drop_style
        .style()
        .filter(|_| activity.drop_target)
        .and_then(&read);
    let pressed = || {
        props
            .pressed_style
            .style()
            .filter(|_| activity.pressed)
            .and_then(&read)
    };
    let hovered = || {
        props
            .hover_style
            .style()
            .filter(|_| activity.hovered)
            .and_then(&read)
    };
    let inactive = || {
        props
            .inactive_style
            .style()
            .filter(|_| activity.inactive)
            .and_then(&read)
    };
    drop.or_else(|| {
        props
            .selected_style
            .style()
            .filter(|_| activity.selected)
            .and_then(&read)
    })
    .or_else(inactive)
    .or_else(pressed)
    .or_else(hovered)
    .or_else(|| {
        props
            .focus_style
            .style()
            .filter(|_| activity.focused)
            .and_then(&read)
    })
    .or_else(|| read(&props.style))
}

/// Whether the hover chain must reach this node to show it correctly: it has a hover
/// overlay or a cursor. Such nodes get hit regions even without press interest.
pub(crate) fn hover_relevant(props: &Props) -> bool {
    !props.hover_style.is_empty()
        || props
            .selected_style
            .style()
            .is_some_and(|style| style.cursor.is_some())
        || props.style.cursor.is_some()
        || props
            .pressed_style
            .style()
            .is_some_and(|style| style.cursor.is_some())
        || props
            .inactive_style
            .style()
            .is_some_and(|style| style.cursor.is_some())
}

/// The cursor a hovered node with `props` declares itself, given whether it is pressed,
/// focus-visible and in a window that is not key.
pub(crate) fn own_cursor(
    props: &Props,
    pressed: bool,
    focused: bool,
    inactive: bool,
) -> Option<Cursor> {
    field(
        props,
        Activity {
            inactive,
            focused,
            hovered: true,
            pressed,
            drop_target: false,
            selected: false,
        },
        |style| style.cursor,
    )
}

/// What setting a style's fields can change, by the work it takes to show.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent consequences of one overlay, not states of one machine"
)]
pub(crate) struct Reach {
    /// Taffy styles or clipping: a relayout like an ordinary style update.
    pub(crate) layout: bool,
    /// Text runs or metrics: a paragraph rebuild, which itself decides between a
    /// repaint and a remeasure.
    pub(crate) text: bool,
    /// Backgrounds, borders, radii, shadows or opacity: a repaint.
    pub(crate) paint: bool,
    /// The pointer cursor.
    pub(crate) cursor: bool,
}

/// Classifies every field `style` sets. Destructuring is exhaustive, so a new style
/// field fails to compile here until it is classified.
pub(crate) fn reach(style: &Style) -> Reach {
    let Style {
        direction,
        justify,
        align,
        flex_wrap,
        align_content,
        align_self,
        aspect_ratio,
        gap,
        row_gap,
        column_gap,
        padding,
        margin,
        width,
        height,
        min_width,
        min_height,
        max_width,
        max_height,
        grow,
        shrink,
        basis,
        background,
        border_width,
        border_color,
        border_radius,
        border_style,
        opacity,
        color,
        font_size,
        font_weight,
        font_family,
        font_style,
        font_numeric_spacing,
        line_height,
        text_align,
        text_decoration_line,
        text_decoration_color,
        overflow,
        cursor,
        shadow,
        // Timing declarations alone change neither target geometry nor paint.
        transition_duration: _,
        transition_easing: _,
        position,
        inset,
    } = style;
    Reach {
        layout: direction.is_some()
            || justify.is_some()
            || align.is_some()
            || flex_wrap.is_some()
            || align_content.is_some()
            || align_self.is_some()
            || aspect_ratio.is_some()
            || gap.is_some()
            || row_gap.is_some()
            || column_gap.is_some()
            || padding.is_some()
            || margin.is_some()
            || width.is_some()
            || height.is_some()
            || min_width.is_some()
            || min_height.is_some()
            || max_width.is_some()
            || max_height.is_some()
            || grow.is_some()
            || shrink.is_some()
            || basis.is_some()
            || border_width.is_some()
            || overflow.is_some()
            || position.is_some()
            || inset.is_some(),
        // A span's opacity is baked into its runs; a paragraph's is painted.
        text: color.is_some()
            || font_size.is_some()
            || font_weight.is_some()
            || font_family.is_some()
            || font_style.is_some()
            || font_numeric_spacing.is_some()
            || line_height.is_some()
            || text_align.is_some()
            || text_decoration_line.is_some()
            || text_decoration_color.is_some()
            || opacity.is_some(),
        paint: background.is_some()
            || border_color.is_some()
            || border_width.is_some()
            || border_radius.is_some()
            || border_style.is_some()
            || shadow.is_some()
            || opacity.is_some(),
        cursor: cursor.is_some(),
    }
}
