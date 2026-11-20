use crate::Overlay;
use crate::protocol::{ActivityIndicatorProps, Props};

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent animation, visibility and interaction flags"
)]
pub(in crate::protocol) struct Wire {
    #[serde(default = "super::indicator_default_true")]
    animating: bool,
    #[serde(default)]
    style: crate::StyleStorage,
    #[serde(default)]
    hover_style: Overlay,
    #[serde(default)]
    pressed_style: Overlay,
    #[serde(default)]
    focus_style: Overlay,
    #[serde(default)]
    press: bool,
    #[serde(default)]
    focusable: bool,
    #[serde(default)]
    hidden: bool,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::accessibility::wire::decode_declaration"
    )]
    accessibility: Option<Box<crate::Accessibility>>,
}

impl From<super::MapOnly<Wire>> for ActivityIndicatorProps {
    fn from(super::MapOnly(wire): super::MapOnly<Wire>) -> Self {
        Self {
            animating: wire.animating,
            props: Props {
                style: wire.style,
                hover_style: wire.hover_style,
                pressed_style: wire.pressed_style,
                focus_style: wire.focus_style,
                press: wire.press,
                focusable: wire.focusable,
                hidden: wire.hidden,
                accessibility: wire.accessibility,
                ..Props::default()
            },
        }
    }
}

impl From<ActivityIndicatorProps> for Wire {
    fn from(indicator: ActivityIndicatorProps) -> Self {
        Self {
            animating: indicator.animating,
            style: indicator.props.style,
            hover_style: indicator.props.hover_style,
            pressed_style: indicator.props.pressed_style,
            focus_style: indicator.props.focus_style,
            press: indicator.props.press,
            focusable: indicator.props.focusable,
            hidden: indicator.props.hidden,
            accessibility: indicator.props.accessibility,
        }
    }
}
