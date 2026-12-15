use crate::Overlay;
use crate::protocol::{ImageProps, ImageRequest, Props, ResizeMode};

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent native event interests and common state flags"
)]
pub(in crate::protocol) struct Wire {
    #[serde(deserialize_with = "super::map_only")]
    source: ImageRequest,
    #[serde(default)]
    resize_mode: ResizeMode,
    #[serde(default)]
    load_start: bool,
    #[serde(default)]
    load: bool,
    #[serde(default)]
    error: bool,
    #[serde(default)]
    style: crate::StyleStorage,
    #[serde(default)]
    hover_style: Overlay,
    #[serde(default)]
    pressed_style: Overlay,
    #[serde(default)]
    focus_style: Overlay,
    #[serde(default, skip_serializing_if = "Overlay::is_empty")]
    inactive_style: Overlay,
    #[serde(default)]
    press: bool,
    #[serde(default)]
    focusable: crate::Focusable,
    #[serde(default)]
    hidden: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    layout_change: bool,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::accessibility::wire::decode_declaration"
    )]
    accessibility: Option<Box<crate::Accessibility>>,
}

impl From<super::MapOnly<Wire>> for ImageProps {
    fn from(super::MapOnly(wire): super::MapOnly<Wire>) -> Self {
        Self {
            source: std::sync::Arc::new(wire.source),
            resize_mode: wire.resize_mode,
            load_start: wire.load_start,
            load: wire.load,
            error: wire.error,
            props: Props {
                style: wire.style,
                hover_style: wire.hover_style,
                pressed_style: wire.pressed_style,
                focus_style: wire.focus_style,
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
        }
    }
}

impl From<ImageProps> for Wire {
    fn from(image: ImageProps) -> Self {
        Self {
            source: std::sync::Arc::unwrap_or_clone(image.source),
            resize_mode: image.resize_mode,
            load_start: image.load_start,
            load: image.load,
            error: image.error,
            style: image.props.style,
            hover_style: image.props.hover_style,
            pressed_style: image.props.pressed_style,
            inactive_style: image.props.view.inactive_style.clone(),
            layout_change: image.props.view.layout_change,
            focus_style: image.props.focus_style,
            press: image.props.press,
            focusable: image.props.focusable,
            hidden: image.props.hidden,
            accessibility: image.props.accessibility,
        }
    }
}
