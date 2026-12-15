use crate::Overlay;
use crate::protocol::{
    Combobox, FocusGroup, Layer, ListConfig, Patch, PropsPatch, Scroll, TextInputPatch,
};

/// The flat wire record. Field order matches the order before the input fields
/// moved out of line, so serialized patches are unchanged.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::protocol) struct Wire {
    #[serde(default)]
    min: Patch<crate::slider::wire::SliderNumber>,
    #[serde(default)]
    date: Patch<Box<crate::DateMode>>,
    #[serde(default)]
    wraps: Patch<bool>,
    #[serde(default)]
    autorepeat: Patch<bool>,
    #[serde(default)]
    max: Patch<crate::slider::wire::SliderNumber>,
    #[serde(default)]
    step: Patch<crate::slider::wire::StepNumber>,
    #[serde(default)]
    disabled: Patch<bool>,
    #[serde(default)]
    value_change: Patch<bool>,
    #[serde(default)]
    slide: Patch<bool>,
    #[serde(default)]
    track_color: Patch<crate::Color>,
    #[serde(default)]
    fill_color: Patch<crate::Color>,
    #[serde(default)]
    thumb_color: Patch<crate::Color>,

    #[serde(default)]
    animating: Patch<bool>,
    #[serde(default, deserialize_with = "super::map_only_patch")]
    source: crate::protocol::Patch<crate::protocol::ImageRequest>,
    #[serde(default)]
    resize_mode: crate::protocol::Patch<crate::protocol::ResizeMode>,
    #[serde(default)]
    load_start: crate::protocol::Patch<bool>,
    #[serde(default)]
    load: crate::protocol::Patch<bool>,
    #[serde(default)]
    error: crate::protocol::Patch<bool>,

    #[serde(default)]
    default_value: Patch<crate::slider::wire::DefaultValue>,
    #[serde(default)]
    placeholder: Patch<String>,
    #[serde(default)]
    editable: Patch<bool>,
    #[serde(default)]
    secure: Patch<bool>,
    #[serde(default)]
    max_length_utf16: Patch<usize>,
    #[serde(default)]
    value: Patch<crate::slider::wire::DefaultValue>,
    #[serde(default)]
    change_text: Patch<bool>,
    #[serde(default)]
    submit: Patch<bool>,
    #[serde(default)]
    multiline: Patch<crate::Multiline>,
    #[serde(default)]
    combobox: Patch<Box<Combobox>>,
    #[serde(default)]
    style: Patch<crate::StyleStorage>,
    #[serde(default)]
    hover_style: Patch<Overlay>,
    #[serde(default)]
    focus_style: Patch<Overlay>,
    #[serde(default)]
    pressed_style: Patch<Overlay>,
    #[serde(default)]
    press: Patch<bool>,
    #[serde(default)]
    context_menu: Patch<bool>,
    #[serde(default)]
    selectable: Patch<bool>,
    #[serde(default)]
    number_of_lines: Patch<std::num::NonZeroU16>,
    #[serde(default)]
    ellipsize_mode: Patch<crate::protocol::EllipsizeMode>,
    #[serde(default)]
    focusable: Patch<bool>,
    #[serde(default)]
    hidden: Patch<bool>,
    #[serde(default)]
    scroll: Patch<Scroll>,
    #[serde(default)]
    list: Patch<Box<ListConfig>>,
    #[serde(default)]
    accessibility: Patch<crate::Accessibility>,
    #[serde(default)]
    layer: Patch<Layer>,
    #[serde(default)]
    focus_group: Patch<FocusGroup>,
    #[serde(default)]
    drop: Patch<crate::protocol::Drop>,
    #[serde(default, deserialize_with = "super::decode_true_patch")]
    window_drag: Patch<bool>,
    #[serde(default)]
    drop_style: Patch<Overlay>,
    #[serde(default)]
    selected_style: Patch<Overlay>,
    #[serde(default)]
    inactive_style: Patch<Overlay>,
    #[serde(default)]
    split: Patch<crate::Split>,
    #[serde(default)]
    split_pane: Patch<crate::SplitPane>,
    #[serde(default)]
    outline_row: Patch<crate::OutlineRow>,
    #[serde(default)]
    table: Patch<crate::Table>,
    #[serde(default)]
    table_cell: Patch<crate::TableCell>,
    #[serde(default)]
    chevron: Patch<crate::Chevron>,
    #[serde(default)]
    focus_entry: Patch<u32>,
    #[serde(default)]
    toolbar: Patch<crate::Toolbar>,
}

impl From<super::MapOnly<Wire>> for PropsPatch {
    fn from(super::MapOnly(wire): super::MapOnly<Wire>) -> Self {
        let image = crate::protocol::ImagePatch {
            source: wire.source,
            resize_mode: wire.resize_mode,
            load_start: wire.load_start,
            load: wire.load,
            error: wire.error,
        };
        let stepper = crate::StepperPatch {
            date: wire.date,
            wraps: wire.wraps,
            autorepeat: wire.autorepeat,
        };
        let mut slider = crate::SliderPatch {
            stepper: (!stepper.is_keep()).then(|| Box::new(stepper)),
            min: wire.min.map_number(),
            max: wire.max.map_number(),
            step: wire.step.map_number(),
            disabled: wire.disabled,
            value_change: wire.value_change,
            slide: wire.slide,
            track_color: wire.track_color,
            fill_color: wire.fill_color,
            thumb_color: wire.thumb_color,
            ..crate::SliderPatch::default()
        };
        let default_value = match wire.default_value {
            Patch::Keep => Patch::Keep,
            Patch::Reset => Patch::Reset,
            Patch::Set(crate::slider::wire::DefaultValue::Text(text)) => Patch::Set(text),
            Patch::Set(crate::slider::wire::DefaultValue::Number(number)) => {
                slider.default_value = Patch::Set(number.0);
                Patch::Keep
            }
        };
        let value = match wire.value {
            Patch::Keep => Patch::Keep,
            Patch::Reset => Patch::Reset,
            Patch::Set(crate::slider::wire::DefaultValue::Text(text)) => Patch::Set(text),
            Patch::Set(crate::slider::wire::DefaultValue::Number(number)) => {
                slider.value = Patch::Set(number.0);
                Patch::Keep
            }
        };
        let input = TextInputPatch {
            default_value,
            placeholder: wire.placeholder,
            editable: wire.editable,
            secure: wire.secure,
            max_length_utf16: wire.max_length_utf16,
            value,
            change_text: wire.change_text,
            submit: wire.submit,
            multiline: wire.multiline,
            combobox: wire.combobox,
        };
        Self {
            slider: (!slider.is_keep()).then(|| Box::new(slider)),
            animating: wire.animating,
            // Patches without input fields, nearly all of them, allocate nothing.
            input: (!input.is_keep()).then(|| Box::new(input)),
            image: (!image.is_keep()).then(|| Box::new(image)),
            style: wire.style,
            hover_style: wire.hover_style,
            focus_style: wire.focus_style,
            pressed_style: wire.pressed_style,
            press: wire.press,
            context_menu: wire.context_menu,
            selectable: wire.selectable,
            focusable: wire.focusable,
            hidden: wire.hidden,
            scroll: wire.scroll,
            list: match wire.list {
                Patch::Keep => None,
                Patch::Reset => Some(Box::new(Patch::Reset)),
                Patch::Set(config) => Some(Box::new(Patch::Set(*config))),
            },
            accessibility: (wire.accessibility != Patch::Keep)
                .then(|| Box::new(wire.accessibility)),
            // Explicit keep normalises to absence, as `list` does.
            view: crate::protocol::ViewPatch {
                focus_group: wire.focus_group,
                layer: (wire.layer != Patch::Keep).then(|| Box::new(wire.layer)),
                drop: wire.drop,
                window_drag: wire.window_drag,
                drop_style: wire.drop_style,
                selected_style: wire.selected_style,
                inactive_style: wire.inactive_style,
                number_of_lines: wire.number_of_lines,
                ellipsize_mode: wire.ellipsize_mode,
                split: wire.split,
                split_pane: wire.split_pane,
                outline_row: wire.outline_row,
                table: wire.table,
                table_cell: wire.table_cell,
                chevron: wire.chevron,
                focus_entry: wire.focus_entry,
                toolbar: wire.toolbar,
            }
            .into(),
        }
    }
}

impl From<PropsPatch> for Wire {
    fn from(patch: PropsPatch) -> Self {
        let mut slider = patch.slider.map(|slider| *slider).unwrap_or_default();
        let stepper = slider
            .stepper
            .take()
            .map(|stepper| *stepper)
            .unwrap_or_default();
        let image = patch.image.map(|image| *image).unwrap_or_default();
        let input = patch.input.map(|input| *input).unwrap_or_default();
        Self {
            date: stepper.date,
            wraps: stepper.wraps,
            autorepeat: stepper.autorepeat,
            min: slider.min.into_number(),
            max: slider.max.into_number(),
            step: slider.step.into_number(),
            disabled: slider.disabled,
            value_change: slider.value_change,
            slide: slider.slide,
            track_color: slider.track_color,
            fill_color: slider.fill_color,
            thumb_color: slider.thumb_color,
            animating: patch.animating,
            source: image.source,
            resize_mode: image.resize_mode,
            load_start: image.load_start,
            load: image.load,
            error: image.error,
            default_value: match slider.default_value {
                Patch::Set(value) => Patch::Set(crate::slider::wire::DefaultValue::Number(
                    crate::slider::wire::SliderNumber(value),
                )),
                Patch::Reset => Patch::Reset,
                Patch::Keep => match input.default_value {
                    Patch::Keep => Patch::Keep,
                    Patch::Reset => Patch::Reset,
                    Patch::Set(text) => Patch::Set(crate::slider::wire::DefaultValue::Text(text)),
                },
            },
            placeholder: input.placeholder,
            editable: input.editable,
            secure: input.secure,
            max_length_utf16: input.max_length_utf16,
            value: match slider.value {
                Patch::Reset => Patch::Reset,
                Patch::Set(value) => Patch::Set(crate::slider::wire::DefaultValue::Number(
                    crate::slider::wire::SliderNumber(value),
                )),
                Patch::Keep => match input.value {
                    Patch::Keep => Patch::Keep,
                    Patch::Reset => Patch::Reset,
                    Patch::Set(text) => Patch::Set(crate::slider::wire::DefaultValue::Text(text)),
                },
            },
            change_text: input.change_text,
            submit: input.submit,
            multiline: input.multiline,
            combobox: input.combobox,
            style: patch.style,
            hover_style: patch.hover_style,
            focus_style: patch.focus_style,
            pressed_style: patch.pressed_style,
            press: patch.press,
            context_menu: patch.context_menu,
            selectable: patch.selectable,
            focusable: patch.focusable,
            hidden: patch.hidden,
            scroll: patch.scroll,
            list: match patch.list.map(|update| *update).unwrap_or_default() {
                Patch::Keep => Patch::Keep,
                Patch::Reset => Patch::Reset,
                Patch::Set(config) => Patch::Set(Box::new(config)),
            },
            accessibility: patch
                .accessibility
                .map(|accessibility| *accessibility)
                .unwrap_or_default(),
            focus_group: patch.view.focus_group.clone(),
            layer: patch
                .view
                .layer
                .clone()
                .map(|layer| *layer)
                .unwrap_or_default(),
            drop: patch.view.drop.clone(),
            window_drag: patch.view.window_drag.clone(),
            drop_style: patch.view.drop_style.clone(),
            selected_style: patch.view.selected_style.clone(),
            inactive_style: patch.view.inactive_style.clone(),
            number_of_lines: patch.view.number_of_lines.clone(),
            ellipsize_mode: patch.view.ellipsize_mode.clone(),
            split: patch.view.split.clone(),
            split_pane: patch.view.split_pane.clone(),
            outline_row: patch.view.outline_row.clone(),
            table: patch.view.table.clone(),
            table_cell: patch.view.table_cell.clone(),
            chevron: patch.view.chevron.clone(),
            focus_entry: patch.view.focus_entry.clone(),
            toolbar: patch.view.toolbar.clone(),
        }
    }
}
