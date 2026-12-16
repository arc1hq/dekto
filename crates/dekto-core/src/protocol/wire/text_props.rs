use crate::Overlay;
use crate::protocol::{Props, Scroll};

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "press, context-menu, focus and visibility flags are independent wire fields"
)]
struct TextProps {
    #[serde(default)]
    style: crate::StyleStorage,
    #[serde(default)]
    hover_style: Overlay,
    #[serde(default)]
    focus_style: Overlay,
    #[serde(default)]
    pressed_style: Overlay,
    #[serde(default)]
    selected_style: Overlay,
    #[serde(default)]
    inactive_style: Overlay,
    #[serde(default)]
    press: bool,
    #[serde(default)]
    context_menu: bool,
    #[serde(default)]
    selectable: bool,
    #[serde(default, deserialize_with = "super::present")]
    number_of_lines: Option<std::num::NonZeroU16>,
    #[serde(default)]
    ellipsize_mode: crate::protocol::EllipsizeMode,
    #[serde(default)]
    focusable: crate::Focusable,
    #[serde(default)]
    hidden: bool,
    #[serde(default)]
    layout_change: bool,
    #[serde(
        default,
        deserialize_with = "crate::accessibility::wire::decode_declaration"
    )]
    accessibility: Option<Box<crate::Accessibility>>,
}

#[derive(serde::Serialize)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "press, context-menu, focus and visibility flags are independent wire fields"
)]
struct TextPropsRef<'a> {
    style: &'a crate::Style,
    #[serde(skip_serializing_if = "empty")]
    hover_style: &'a Overlay,
    #[serde(skip_serializing_if = "empty")]
    focus_style: &'a Overlay,
    #[serde(skip_serializing_if = "empty")]
    pressed_style: &'a Overlay,
    #[serde(skip_serializing_if = "empty")]
    selected_style: &'a Overlay,
    #[serde(skip_serializing_if = "empty")]
    inactive_style: &'a Overlay,
    press: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    context_menu: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    selectable: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    number_of_lines: Option<std::num::NonZeroU16>,
    #[serde(skip_serializing_if = "is_tail")]
    ellipsize_mode: crate::protocol::EllipsizeMode,
    focusable: crate::Focusable,
    hidden: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    layout_change: bool,
    #[serde(skip_serializing_if = "undeclared")]
    accessibility: &'a Option<Box<crate::Accessibility>>,
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde skip predicates receive a reference to the serialized field"
)]
fn is_tail(mode: &crate::protocol::EllipsizeMode) -> bool {
    *mode == crate::protocol::EllipsizeMode::Tail
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde passes a reference to the borrowed field"
)]
fn empty(overlay: &&Overlay) -> bool {
    overlay.is_empty()
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde passes a reference to the borrowed field"
)]
fn undeclared(declaration: &&Option<Box<crate::Accessibility>>) -> bool {
    declaration.is_none()
}

pub(in crate::protocol) fn serialize<S: serde::Serializer>(
    props: &Props,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    if props.scroll != Scroll::None
        || props.list.is_some()
        || props.layer.is_some()
        || props.focus_group.is_some()
        || props.window_drag
        || props.focus_ring
        || props.drop.is_some()
        || !props.drop_style.is_empty()
        || props.outline_row.is_some()
        || props.table.is_some()
        || props.table_cell.is_some()
        || props.chevron.is_some()
        || props.focus_entry.is_some()
        || props.toolbar.is_some()
        || props.stick_to_end
        || props.at_end_change
        || props.default_action
    {
        return Err(serde::ser::Error::custom(
            "text has no scroll, list, layer or focus_group prop",
        ));
    }
    serde::Serialize::serialize(
        &TextPropsRef {
            style: &props.style,
            hover_style: &props.hover_style,
            focus_style: &props.focus_style,
            pressed_style: &props.pressed_style,
            selected_style: &props.selected_style,
            inactive_style: &props.inactive_style,
            press: props.press,
            context_menu: props.context_menu,
            selectable: props.selectable,
            number_of_lines: props.number_of_lines,
            ellipsize_mode: props.ellipsize_mode,
            focusable: props.focusable,
            hidden: props.hidden,
            layout_change: props.layout_change,
            accessibility: &props.accessibility,
        },
        serializer,
    )
}

pub(in crate::protocol) fn deserialize<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Props, D::Error> {
    let super::MapOnly(TextProps {
        style,
        hover_style,
        focus_style,
        pressed_style,
        selected_style,
        inactive_style,
        press,
        context_menu,
        selectable,
        number_of_lines,
        ellipsize_mode,
        focusable,
        hidden,
        layout_change,
        accessibility,
    }) = serde::Deserialize::deserialize(deserializer)?;
    Ok(Props {
        style,
        hover_style,
        focus_style,
        pressed_style,
        press,
        context_menu,
        selectable,
        focusable,
        hidden,
        scroll: Scroll::None,
        list: None,
        accessibility,
        view: crate::protocol::ViewDeclarations {
            number_of_lines,
            ellipsize_mode,
            selected_style,
            inactive_style,
            layout_change,
            ..crate::protocol::ViewDeclarations::default()
        }
        .into(),
        focus_group: None,
    })
}
