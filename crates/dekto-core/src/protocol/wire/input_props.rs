use crate::Overlay;
use crate::protocol::{Combobox, Props, TextInputProps};

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "subscription, visibility and editability flags are independent wire fields"
)]
pub(in crate::protocol) struct Wire {
    #[serde(default)]
    style: crate::StyleStorage,
    #[serde(default)]
    hover_style: Overlay,
    #[serde(default)]
    focus_style: Overlay,
    #[serde(default)]
    pressed_style: Overlay,
    #[serde(default, skip_serializing_if = "Overlay::is_empty")]
    inactive_style: Overlay,
    #[serde(default)]
    press: bool,
    #[serde(default = "focusable")]
    focusable: crate::Focusable,
    #[serde(default)]
    hidden: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    layout_change: bool,
    #[serde(default)]
    default_value: String,
    #[serde(default)]
    placeholder: String,
    #[serde(default = "enabled")]
    editable: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    secure: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    frame: bool,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    max_length_utf16: Option<usize>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    value: Option<String>,
    #[serde(default)]
    change_text: bool,
    #[serde(default)]
    submit: bool,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    multiline: Option<crate::Multiline>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    combobox: Option<Box<Combobox>>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::accessibility::wire::decode_declaration"
    )]
    accessibility: Option<Box<crate::Accessibility>>,
}

fn focusable() -> crate::Focusable {
    crate::Focusable::Yes
}

fn enabled() -> bool {
    true
}

fn present<'de, D: serde::Deserializer<'de>, T: serde::Deserialize<'de>>(
    deserializer: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(deserializer).map(Some)
}

impl From<super::MapOnly<Wire>> for TextInputProps {
    fn from(super::MapOnly(wire): super::MapOnly<Wire>) -> Self {
        Self {
            props: Props {
                style: wire.style,
                hover_style: wire.hover_style,
                focus_style: wire.focus_style,
                pressed_style: wire.pressed_style,
                press: wire.press,
                focusable: wire.focusable,
                hidden: wire.hidden,
                accessibility: wire.accessibility,
                view: crate::protocol::ViewDeclarations {
                    inactive_style: wire.inactive_style,
                    layout_change: wire.layout_change,
                    ..crate::protocol::ViewDeclarations::default()
                }
                .into(),
                ..Props::default()
            },
            default_value: wire.default_value,
            placeholder: wire.placeholder,
            editable: wire.editable,
            secure: wire.secure,
            frame: wire.frame,
            max_length_utf16: wire.max_length_utf16,
            value: wire.value,
            change_text: wire.change_text,
            submit: wire.submit,
            multiline: wire.multiline,
            combobox: wire.combobox,
        }
    }
}

impl From<TextInputProps> for Wire {
    fn from(input: TextInputProps) -> Self {
        Self {
            style: input.props.style,
            hover_style: input.props.hover_style,
            focus_style: input.props.focus_style,
            inactive_style: input.props.view.inactive_style.clone(),
            layout_change: input.props.view.layout_change,
            pressed_style: input.props.pressed_style,
            press: input.props.press,
            focusable: input.props.focusable,
            hidden: input.props.hidden,
            default_value: input.default_value,
            placeholder: input.placeholder,
            editable: input.editable,
            secure: input.secure,
            frame: input.frame,
            max_length_utf16: input.max_length_utf16,
            value: input.value,
            change_text: input.change_text,
            submit: input.submit,
            multiline: input.multiline,
            combobox: input.combobox,
            accessibility: input.props.accessibility,
        }
    }
}
