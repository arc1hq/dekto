//! The Mac's text-field frame around a `TextInput` that has no box of its own (HUE-1).
//!
//! JS decides which input has it and sends `frame`; this fills the style fields such an
//! input leaves unset. Layout, decoration and text all read the filled style, so a framed
//! input is drawn, measured, hit and ringed as one whose app wrote the same style.
use super::{Kind, NodeKind, NodeRef, Props, Style};
use crate::{
    overlay::{self, Activity},
    selection_colors::TextInks,
};
use dekto_core::{Color, ColorValue, Corners, Edges, NonNegative};
use gpui::Hsla;
use std::borrow::Cow;

/// The date field's bezel, which is the same `NSTextField` bezel
/// (`StepperColors::bezel`), as a pair, so a change of appearance resolves it again like
/// any declared colour.
const FACE: ColorValue = pair(255, 30);

/// The bezel's 1 pt line (`StepperColors::bezel_border`).
const LINE: ColorValue = pair(243, 40);

/// The bezel corner `AppKit` draws (CUA-4).
const RADIUS: f64 = 6.375;

/// Between the 1 pt line and the text: with it, the text starts 4 pt below the top of the
/// frame and 6 pt from its side.
const PADDING_VERTICAL: f64 = 3.0;
const PADDING_HORIZONTAL: f64 = 5.0;

/// The system font size `AppKit` gives a regular text field, and its line.
const FONT_SIZE: f64 = 13.0;
const LINE_HEIGHT: f64 = 16.0;

/// The alpha of a disabled text field's value, of 255, in both appearances.
const DISABLED_ALPHA: f32 = 63.0 / 255.0;

const fn pair(light: u8, dark: u8) -> ColorValue {
    const fn grey(level: u8) -> Color {
        Color {
            r: level,
            g: level,
            b: level,
            a: 255,
        }
    }
    ColorValue::Pair {
        light: grey(light),
        dark: grey(dark),
    }
}

/// Whether `node` is a `TextInput` that declares the frame.
pub(super) fn framed(node: NodeRef<'_>) -> bool {
    matches!(node.kind(), NodeKind::Element(Kind::TextInput(input)) if input.frame)
}

/// The style `node` is drawn with in `activity`: `overlay::effective`, with the frame in
/// the fields a framed input leaves unset. Any field the app or an active overlay sets
/// wins. Borrowed, with no allocation, unless an overlay or the frame sets a field.
pub(super) fn effective<'node>(
    node: NodeRef<'_>,
    props: &'node Props,
    activity: Activity,
) -> Cow<'node, Style> {
    let mut style = overlay::effective(props, activity);
    if framed(node) {
        fill(style.to_mut());
    }
    style
}

fn fill(style: &mut Style) {
    let points = |value| {
        NonNegative::new(value)
            .unwrap_or_else(|_| unreachable!("the frame's metrics are finite and positive"))
    };
    style.background.get_or_insert(FACE);
    style.border_color.get_or_insert(LINE);
    style
        .border_width
        .get_or_insert_with(|| Edges::all(points(1.0)));
    style
        .border_radius
        .get_or_insert_with(|| Corners::all(points(RADIUS)));
    style.padding.get_or_insert_with(|| {
        let (vertical, horizontal) = (points(PADDING_VERTICAL), points(PADDING_HORIZONTAL));
        Edges::from([vertical, horizontal, vertical, horizontal])
    });
    // An app's own size keeps the line height that follows it.
    if style.font_size.is_none() {
        style.font_size = Some(points(FONT_SIZE));
        style.line_height.get_or_insert_with(|| points(LINE_HEIGHT));
    }
}

/// The inks of the value and the placeholder of input `node`, from the window's `ink`. A
/// framed input that is disabled draws both as a disabled `NSTextField` draws its value;
/// any other input that is disabled is the app's to grey, as its box is.
pub(super) fn inks(node: NodeRef<'_>, props: &Props, ink: TextInks) -> TextInks {
    if !framed(node) || !super::nodes::declares_disabled(props) {
        return ink;
    }
    let disabled = Hsla {
        a: DISABLED_ALPHA,
        ..ink.label
    };
    TextInks {
        label: disabled,
        placeholder: disabled,
    }
}
