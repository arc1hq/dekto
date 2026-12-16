//! The kind of a created node and the props of each kind: View, Text, Image, Slider,
//! Stepper, `ActivityIndicator` and `TextInput`, with the `common` keys they share.
use super::values::{number_of_lines, slider_number, slider_step};
use super::{
    At, Atom, Budget, DecodeError, Decoder, Field, Keys, Persistent, Presence, Reason, Scanned,
    boolean, common, fail, id, integer, starts_with, text, true_only, variant, view,
};
use dekto_core::{
    AccessibilityRole, FocusGroup, FocusGroupActivation, FocusGroupOrientation, Focusable, Kind,
    Overlay, Props, Scroll,
};
use rquickjs::Value;

impl Decoder<'_> {
    pub(super) fn kind(&mut self, value: Value<'_>) -> Result<Kind, DecodeError> {
        scan_list! {
            kind {
                view,
                text,
                raw,
                text_input,
                image,
                activity_indicator,
                slider,
                stepper,
            }
        }

        let object = self.scanned(value, &kind::keys(self.keys))?;
        let kind = match object.present {
            kind::stepper => object
                .required(kind::field::stepper, |value| self.stepper(value))
                .map(|stepper| Kind::Stepper(Box::new(stepper))),
            kind::slider => object
                .required(kind::field::slider, |value| self.slider(value))
                .map(|slider| Kind::Slider(Box::new(slider))),
            kind::activity_indicator => object
                .required(kind::field::activity_indicator, |value| {
                    self.indicator(value)
                })
                .map(|indicator| Kind::ActivityIndicator(Box::new(indicator))),
            kind::image => object
                .required(kind::field::image, |value| self.image(value))
                .map(|image| Kind::Image(Box::new(image))),
            kind::view => object
                .required(kind::field::view, |value| self.view_props(value))
                .map(Kind::View),
            kind::text => object
                .required(kind::field::text, |value| self.text_props(value))
                .map(Kind::Text),
            kind::text_input => object
                .required(kind::field::text_input, |value| self.input(value))
                .map(|input| Kind::TextInput(Box::new(input))),
            kind::raw => object
                .required(kind::field::raw, |value| self.raw(value))
                .map(Kind::Raw),
            _ => Err(fail(Reason::VariantCount)),
        }?;
        let props = match &kind {
            Kind::View(props) | Kind::Text(props) => props,
            Kind::Image(props) => &props.props,
            Kind::Slider(props) => &props.props,
            Kind::Stepper(props) => &props.props,
            Kind::ActivityIndicator(props) => &props.props,
            Kind::TextInput(_) | Kind::Raw(_) => return Ok(kind),
        };
        if props
            .accessibility
            .as_ref()
            .and_then(|declaration| declaration.role)
            == Some(AccessibilityRole::SearchBox)
        {
            return Err(fail(Reason::Type("searchbox role requires TextInput")));
        }
        Ok(kind)
    }

    /// Decodes View props. `scroll` sits between `hidden` and `focus_style` and `list`
    /// after `focusable`, because the read order decides which bad field is reported
    /// first.
    fn view_props(&mut self, value: Value<'_>) -> Result<Props, DecodeError> {
        let object = self.scanned(value, &view::keys(self.keys))?;
        let mut props = Props::default();
        self.common_head(&object, &mut props)?;
        if let Some(scroll) = object.optional(view::field::scroll, variant::<Scroll, 32>)? {
            props.scroll = scroll;
        }
        self.common_tail(&object, &mut props)?;
        if let Some(list) = object.optional(view::field::list, |value| self.list(value))? {
            props.list = Some(list);
        }
        props.accessibility = self.declaration(&object, view::field::accessibility)?;
        if let Some(context_menu) = object.optional(view::field::context_menu, boolean)? {
            props.context_menu = context_menu;
        }
        if let Some(layer) =
            object.optional(view::field::layer, |value| self.layer(value).map(Box::new))?
        {
            props.layer = Some(layer);
        }
        if let Some(group) =
            object.optional(view::field::focus_group, |value| self.focus_group(value))?
        {
            props.focus_group = Some(group);
        }
        if let Some(drop) = object.optional(view::field::drop, |value| self.drop(value))? {
            props.drop = Some(drop);
        }
        if let Some(style) =
            object.optional(view::field::drop_style, |value| self.overlay(value))?
        {
            props.drop_style = style;
        }
        if let Some(style) =
            object.optional(view::field::selected_style, |value| self.overlay(value))?
        {
            props.selected_style = style;
        }
        self.inactive_style(&object, view::field::inactive_style, &mut props)?;
        if let Some(window_drag) = object.optional(view::field::window_drag, true_only)? {
            props.window_drag = window_drag;
        }
        if let Some(focus_ring) = object.optional(view::field::focus_ring, true_only)? {
            props.focus_ring = focus_ring;
        }
        self.view_declarations(&object, &mut props)?;
        Ok(props)
    }

    /// Decodes Text props.
    fn text_props(&mut self, value: Value<'_>) -> Result<Props, DecodeError> {
        let object = self.scanned(value, &text::keys(self.keys))?;
        let mut props = self.common_props(&object, Focusable::No)?;
        props.accessibility = self.declaration(&object, text::field::accessibility)?;
        if let Some(selectable) = object.optional(text::field::selectable, boolean)? {
            props.selectable = selectable;
        }
        if let Some(lines) = object.optional(text::field::number_of_lines, number_of_lines)? {
            props.number_of_lines = Some(lines);
        }
        if let Some(mode) = object.optional(
            text::field::ellipsize_mode,
            variant::<dekto_core::EllipsizeMode, 32>,
        )? {
            props.ellipsize_mode = mode;
        }
        if let Some(context_menu) = object.optional(text::field::context_menu, boolean)? {
            props.context_menu = context_menu;
        }
        if let Some(style) =
            object.optional(text::field::selected_style, |value| self.overlay(value))?
        {
            props.selected_style = style;
        }
        self.inactive_style(&object, text::field::inactive_style, &mut props)?;
        layout_change(&object, text::field::layout_change, &mut props)?;
        Ok(props)
    }

    pub(super) fn drop(&self, value: Value<'_>) -> Result<dekto_core::Drop, DecodeError> {
        scan_list! { drop { files } }

        let object = self.exact(value, &drop::keys(self.keys))?;
        object.required(drop::field::files, true_only)?;
        Ok(dekto_core::Drop { files: true })
    }

    pub(super) fn focus_group(&self, value: Value<'_>) -> Result<FocusGroup, DecodeError> {
        scan_list! { focus_group { orientation, wrap, activation, columns } }

        let object = self.scanned(value, &focus_group::keys(self.keys))?;
        let orientation = object
            .optional(
                focus_group::field::orientation,
                variant::<FocusGroupOrientation, 32>,
            )?
            .unwrap_or_default();
        let wrap = object
            .optional(focus_group::field::wrap, boolean)?
            .unwrap_or(true);
        let activation = object
            .optional(
                focus_group::field::activation,
                variant::<FocusGroupActivation, 32>,
            )?
            .unwrap_or_default();
        let group = FocusGroup::new(orientation, wrap, activation);
        Ok(object
            .optional(focus_group::field::columns, |value| {
                focus_group_columns(group, value)
            })?
            .unwrap_or(group))
    }

    /// Decodes the `common` keys, valid on any shape declared `: common`, with
    /// `focusable` defaulting to `focusable`.
    fn common_props(
        &mut self,
        object: &Scanned<'_, '_>,
        focusable: Focusable,
    ) -> Result<Props, DecodeError> {
        let mut props = Props {
            focusable,
            ..Props::default()
        };
        self.common_head(object, &mut props)?;
        self.common_tail(object, &mut props)?;
        Ok(props)
    }

    /// The `common` keys from `style` through `hidden`; View reads `scroll` next.
    fn common_head(
        &mut self,
        object: &Scanned<'_, '_>,
        props: &mut Props,
    ) -> Result<(), DecodeError> {
        if let Some(style) = object.optional(common::field::style, |value| {
            self.style(value).map(Into::into)
        })? {
            props.style = style;
        }
        if let Some(style) =
            object.optional(common::field::hover_style, |value| self.overlay(value))?
        {
            props.hover_style = style;
        }
        if let Some(style) =
            object.optional(common::field::pressed_style, |value| self.overlay(value))?
        {
            props.pressed_style = style;
        }
        if let Some(press) = object.optional(common::field::press, boolean)? {
            props.press = press;
        }
        if let Some(hidden) = object.optional(common::field::hidden, boolean)? {
            props.hidden = hidden;
        }
        Ok(())
    }

    /// The `common` keys `focus_style` and `focusable`; View reads `list` next.
    fn common_tail(
        &mut self,
        object: &Scanned<'_, '_>,
        props: &mut Props,
    ) -> Result<(), DecodeError> {
        if let Some(style) =
            object.optional(common::field::focus_style, |value| self.overlay(value))?
        {
            props.focus_style = style;
        }
        if let Some(focusable) = object.optional(common::field::focusable, focusable)? {
            props.focusable = focusable;
        }
        Ok(())
    }

    pub(super) fn image_source(
        &mut self,
        value: Value<'_>,
    ) -> Result<dekto_core::ImageRequest, DecodeError> {
        scan_list! { image_request { request, value } }

        let object = self.exact(value, &image_request::keys(self.keys))?;
        Ok(dekto_core::ImageRequest {
            request: object.required(image_request::field::request, image_request_id)?,
            value: object.required(image_request::field::value, |value| self.image_value(value))?,
        })
    }

    fn image_value(&mut self, value: Value<'_>) -> Result<dekto_core::ImageSource, DecodeError> {
        scan_list! { image_source { bundle, file, data, dropped } }

        use dekto_core::{ImageSource, MAX_IMAGE_DATA_BYTES, MAX_IMAGE_PATH_BYTES};

        let source = self.scanned(value, &image_source::keys(self.keys))?;
        match source.present {
            image_source::dropped => source
                .required(image_source::field::dropped, dropped_file)
                .map(ImageSource::Dropped),
            image_source::bundle => source
                .required(image_source::field::bundle, |value| {
                    self.image_text(value, MAX_IMAGE_PATH_BYTES)
                })
                .map(ImageSource::Bundle),
            image_source::file => source
                .required(image_source::field::file, |value| {
                    self.image_text(value, MAX_IMAGE_PATH_BYTES)
                })
                .map(ImageSource::File),
            image_source::data => source
                .required(image_source::field::data, |value| {
                    self.image_text(value, MAX_IMAGE_DATA_BYTES)
                })
                .map(ImageSource::Data),
            _ => Err(fail(Reason::VariantCount)),
        }
    }

    /// A path or data URL: the length is checked against `cap` and the remaining batch
    /// image budget before the string is copied out of the engine.
    fn image_text(&mut self, value: Value<'_>, cap: usize) -> Result<String, DecodeError> {
        let source = text(value, cap.min(self.image_left)).map_err(|mut error| {
            if matches!(error.reason, Reason::Budget(_)) {
                error.reason = Reason::Budget(if self.image_left < cap {
                    Budget::BatchImageBytes
                } else {
                    Budget::ImageBytes
                });
            }
            error
        })?;
        self.image_left -= source.len();
        Ok(source)
    }

    fn slider(&mut self, value: Value<'_>) -> Result<dekto_core::SliderProps, DecodeError> {
        scan_list! {
            slider: common {
                style,
                hover_style,
                pressed_style,
                press,
                hidden,
                focus_style,
                focusable,
                accessibility,
                default_value,
                min,
                max,
                step,
                disabled,
                value_change,
                slide,
                track_color,
                fill_color,
                thumb_color,
                value,
            }
        }

        let object = self.scanned(value, &slider::keys(self.keys))?;
        let mut result = dekto_core::SliderProps {
            props: self.common_props(&object, Focusable::Yes)?,
            ..Default::default()
        };
        if let Some(number) = object.optional(slider::field::value, slider_number)? {
            result.value = Some(number);
        }
        result.props.accessibility = self.declaration(&object, slider::field::accessibility)?;
        if let Some(number) = object.optional(slider::field::default_value, slider_number)? {
            result.default_value = Some(number);
        }
        if let Some(min) = object.optional(slider::field::min, slider_number)? {
            result.min = min;
        }
        if let Some(max) = object.optional(slider::field::max, slider_number)? {
            result.max = max;
        }
        if let Some(step) = object.optional(slider::field::step, slider_step)? {
            result.step = step;
        }
        if let Some(disabled) = object.optional(slider::field::disabled, boolean)? {
            result.disabled = disabled;
        }
        if let Some(value_change) = object.optional(slider::field::value_change, boolean)? {
            result.value_change = value_change;
        }
        if let Some(slide) = object.optional(slider::field::slide, boolean)? {
            result.slide = slide;
        }
        if let Some(color) =
            object.optional(slider::field::track_color, |value| self.color_value(value))?
        {
            result.track_color = Some(color);
        }
        if let Some(color) =
            object.optional(slider::field::fill_color, |value| self.color_value(value))?
        {
            result.fill_color = Some(color);
        }
        if let Some(color) =
            object.optional(slider::field::thumb_color, |value| self.color_value(value))?
        {
            result.thumb_color = Some(color);
        }
        Ok(result)
    }

    fn stepper(&mut self, value: Value<'_>) -> Result<dekto_core::StepperProps, DecodeError> {
        scan_list! {
            stepper: common {
                style,
                hover_style,
                pressed_style,
                press,
                hidden,
                focus_style,
                focusable,
                accessibility,
                default_value,
                min,
                max,
                step,
                disabled,
                value_change,
                wraps,
                autorepeat,
                value,
                date,
            }
        }

        let object = self.scanned(value, &stepper::keys(self.keys))?;
        if object.present.has(stepper::press) {
            return Err(fail(Reason::UnknownField)).field(stepper::field::press.name);
        }
        let mut result = dekto_core::StepperProps {
            props: self.common_props(&object, Focusable::Yes)?,
            ..Default::default()
        };
        if let Some(date) = object.optional(stepper::field::date, |value| self.date_mode(value))? {
            result.date = Some(date);
            result.min = f64::from(dekto_core::MIN_DAY);
            result.max = f64::from(dekto_core::MAX_DAY);
        }
        if let Some(number) = object.optional(stepper::field::value, slider_number)? {
            result.value = Some(number);
        }
        result.props.accessibility = self.declaration(&object, stepper::field::accessibility)?;
        if let Some(number) = object.optional(stepper::field::default_value, slider_number)? {
            result.default_value = Some(number);
        }
        if let Some(min) = object.optional(stepper::field::min, slider_number)? {
            result.min = min;
        }
        if let Some(max) = object.optional(stepper::field::max, slider_number)? {
            result.max = max;
        }
        if let Some(step) = object.optional(stepper::field::step, |value| {
            let step = slider_step(value)?;
            if step <= 0.0 {
                return Err(fail(Reason::UnknownVariant));
            }
            Ok(step)
        })? {
            result.step = step;
        }
        if let Some(disabled) = object.optional(stepper::field::disabled, boolean)? {
            result.disabled = disabled;
        }
        if let Some(value_change) = object.optional(stepper::field::value_change, boolean)? {
            result.value_change = value_change;
        }
        if let Some(wraps) = object.optional(stepper::field::wraps, boolean)? {
            result.wraps = wraps;
        }
        if let Some(autorepeat) = object.optional(stepper::field::autorepeat, boolean)? {
            result.autorepeat = autorepeat;
        }
        Ok(result)
    }

    pub(super) fn date_mode(
        &mut self,
        value: Value<'_>,
    ) -> Result<Box<dekto_core::DateMode>, DecodeError> {
        scan_list! { date_mode { arrows } }

        let object = self.scanned(value, &date_mode::keys(self.keys))?;
        Ok(Box::new(dekto_core::DateMode {
            arrows: object
                .optional(date_mode::field::arrows, boolean)?
                .unwrap_or(true),
        }))
    }

    fn indicator(
        &mut self,
        value: Value<'_>,
    ) -> Result<dekto_core::ActivityIndicatorProps, DecodeError> {
        scan_list! {
            indicator: common {
                style,
                hover_style,
                pressed_style,
                press,
                hidden,
                focus_style,
                focusable,
                animating,
                accessibility,
            }
        }

        let object = self.scanned(value, &indicator::keys(self.keys))?;
        let mut props = self.common_props(&object, Focusable::No)?;
        props.accessibility = self.declaration(&object, indicator::field::accessibility)?;
        Ok(dekto_core::ActivityIndicatorProps {
            props,
            animating: object
                .optional(indicator::field::animating, boolean)?
                .unwrap_or(true),
        })
    }

    fn image(&mut self, value: Value<'_>) -> Result<dekto_core::ImageProps, DecodeError> {
        scan_list! {
            image: common {
                style,
                hover_style,
                pressed_style,
                press,
                hidden,
                focus_style,
                focusable,
                source,
                resize_mode,
                load_start,
                load,
                error,
                accessibility,
                inactive_style,
                layout_change,
            }
        }

        let object = self.scanned(value, &image::keys(self.keys))?;
        object.require(image::field::source)?;
        let mut props = self.common_props(&object, Focusable::No)?;
        props.accessibility = self.declaration(&object, image::field::accessibility)?;
        self.inactive_style(&object, image::field::inactive_style, &mut props)?;
        layout_change(&object, image::field::layout_change, &mut props)?;
        Ok(dekto_core::ImageProps {
            props,
            source: std::sync::Arc::new(
                object.required(image::field::source, |value| self.image_source(value))?,
            ),
            resize_mode: object
                .optional(
                    image::field::resize_mode,
                    variant::<dekto_core::ResizeMode, 16>,
                )?
                .unwrap_or_default(),
            load_start: object
                .optional(image::field::load_start, boolean)?
                .unwrap_or(false),
            load: object
                .optional(image::field::load, boolean)?
                .unwrap_or(false),
            error: object
                .optional(image::field::error, boolean)?
                .unwrap_or(false),
        })
    }

    fn input(&mut self, value: Value<'_>) -> Result<dekto_core::TextInputProps, DecodeError> {
        scan_list! {
            input: common {
                style,
                hover_style,
                pressed_style,
                press,
                hidden,
                focus_style,
                focusable,
                default_value,
                placeholder,
                editable,
                secure,
                frame,
                max_length_utf16,
                value,
                change_text,
                submit,
                accessibility,
                multiline,
                combobox,
                inactive_style,
                layout_change,
            }
        }

        let object = self.scanned(value, &input::keys(self.keys))?;
        let mut props = self.common_props(&object, Focusable::Yes)?;
        props.accessibility = self.declaration(&object, input::field::accessibility)?;
        self.inactive_style(&object, input::field::inactive_style, &mut props)?;
        layout_change(&object, input::field::layout_change, &mut props)?;
        let mut result = dekto_core::TextInputProps {
            props,
            ..dekto_core::TextInputProps::default()
        };
        if let Some(text) = object.optional(input::field::default_value, |value| self.raw(value))? {
            result.default_value = text;
        }
        if let Some(text) = object.optional(input::field::placeholder, |value| self.raw(value))? {
            result.placeholder = text;
        }
        if let Some(editable) = object.optional(input::field::editable, boolean)? {
            result.editable = editable;
        }
        if let Some(secure) = object.optional(input::field::secure, boolean)? {
            result.secure = secure;
        }
        if let Some(frame) = object.optional(input::field::frame, boolean)? {
            result.frame = frame;
        }
        if let Some(length) = object.optional(input::field::max_length_utf16, |value| {
            usize::try_from(integer(value)?).map_err(|_| fail(Reason::Integer))
        })? {
            result.max_length_utf16 = Some(length);
        }
        if let Some(text) = object.optional(input::field::value, |value| self.raw(value))? {
            result.value = Some(text);
        }
        if let Some(change_text) = object.optional(input::field::change_text, boolean)? {
            result.change_text = change_text;
        }
        if let Some(submit) = object.optional(input::field::submit, boolean)? {
            result.submit = submit;
        }
        if let Some(multiline) =
            object.optional(input::field::multiline, |value| self.multiline(value))?
        {
            result.multiline = Some(multiline);
        }
        if let Some(combobox) =
            object.optional(input::field::combobox, |value| self.combobox(value))?
        {
            result.combobox = Some(combobox);
        }
        Ok(result)
    }

    pub(super) fn combobox(
        &mut self,
        value: Value<'_>,
    ) -> Result<Box<dekto_core::Combobox>, DecodeError> {
        scan_list! { combobox { list, button } }

        let object = self.scanned(value, &combobox::keys(self.keys))?;
        Ok(Box::new(dekto_core::Combobox {
            list: object.optional(combobox::field::list, id)?,
            button: object.optional(combobox::field::button, id)?,
        }))
    }

    pub(super) fn multiline(
        &mut self,
        value: Value<'_>,
    ) -> Result<dekto_core::Multiline, DecodeError> {
        scan_list! { multiline { enter, min_lines, max_lines } }

        let object = self.scanned(value, &multiline::keys(self.keys))?;
        let enter = object
            .optional(
                multiline::field::enter,
                variant::<dekto_core::InputEnter, 16>,
            )?
            .unwrap_or(dekto_core::InputEnter::Newline);
        let minimum = object
            .optional(multiline::field::min_lines, integer)?
            .unwrap_or(1);
        let maximum = object.optional(multiline::field::max_lines, integer)?;
        dekto_core::Multiline::new(enter, minimum, maximum)
            .map_err(|error| fail(Reason::Multiline(error)))
    }

    /// A state or drop overlay: `style` enforces map-only decoding.
    pub(super) fn overlay(&self, value: Value<'_>) -> Result<Overlay, DecodeError> {
        self.style(value).map(Overlay::new)
    }

    /// Decodes the inactive-window overlay (v53) when the object carries `field`, the key
    /// in the shape's scan list; View, Text, `TextInput` and Image each list the key.
    fn inactive_style(
        &self,
        object: &Scanned<'_, '_>,
        field: Field,
        props: &mut Props,
    ) -> Result<(), DecodeError> {
        if let Some(style) = object.optional(field, |value| self.overlay(value))? {
            props.inactive_style = style;
        }
        Ok(())
    }
}

/// Decodes the interest in `layout_change` (CTL-1) when the object carries `field`, the key
/// in the shape's scan list; View, Text, `TextInput` and Image each list the key.
pub(super) fn layout_change(
    object: &Scanned<'_, '_>,
    field: Field,
    props: &mut Props,
) -> Result<(), DecodeError> {
    if let Some(layout_change) = object.optional(field, boolean)? {
        props.layout_change = layout_change;
    }
    Ok(())
}

/// A `focusable` value (HUE-1): a boolean, or `"keyboard"` for a node a press does not focus.
pub(super) fn focusable(value: Value<'_>) -> Result<Focusable, DecodeError> {
    if let Some(value) = value.as_bool() {
        return Ok(value.into());
    }
    if !value.is_string() {
        return Err(fail(Reason::Type("boolean or \"keyboard\"")));
    }
    match text(value, 32)?.as_str() {
        "keyboard" => Ok(Focusable::Keyboard),
        _ => Err(fail(Reason::UnknownVariant)),
    }
}

fn focus_group_columns(group: FocusGroup, value: Value<'_>) -> Result<FocusGroup, DecodeError> {
    // Out-of-range integers share the range error with 0 and 1025.
    let columns = u16::try_from(integer(value)?)
        .map_err(|_| fail(dekto_core::FocusGroupError::ColumnsRange.into()))?;
    group
        .with_columns(columns)
        .map_err(|error| fail(error.into()))
}

fn image_request_id(value: Value<'_>) -> Result<dekto_core::ImageRequestId, DecodeError> {
    dekto_core::ImageRequestId::new(integer(value)?).map_err(|error| fail(error.into()))
}

fn dropped_file(value: Value<'_>) -> Result<dekto_core::DroppedFileHandle, DecodeError> {
    u32::try_from(integer(value)?)
        .ok()
        .and_then(dekto_core::DroppedFileHandle::new)
        .ok_or_else(|| fail(Reason::Integer))
}
